//! A device test for the tokens that bind buffers and set state: each
//! generated sequence brings its own index buffer, vertex buffer and front
//! face, and draws indexed.

use alloc::sync::Arc;

use ash::vk;
use ash::vk::IndirectCommandsLayoutUsageFlagsNV as Usage;

use super::device_tests::{buffer, preprocess_buffer, stream};
use super::{
    GeneratedCommands, IndirectCommandsLayout, IndirectCommandsLayoutDesc, Token, TokenKind,
};
use crate::buffer::Buffer;
use crate::device_request::DeviceRequest;
use crate::memory::MemoryUsage;
use crate::pipeline::triangle_scene::{pixel, TriangleScene, SIZE};
use crate::test_fixture::address;
use crate::test_support::{support_for, test_device_with, TestDevice};

/// Direct3D's names for 16-bit and 32-bit indices, which the layout maps
/// to Vulkan's.
const R16_UINT: u32 = 57;
const R32_UINT: u32 = 42;
/// Position then color.
const VERTEX_STRIDE: u32 = 24;
const SEQUENCE_STRIDE: u32 = 56;
const RED: [f32; 4] = [1.0, 0.0, 0.0, 1.0];
const BLUE: [f32; 4] = [0.0, 0.0, 1.0, 1.0];

/// A device with generated graphics commands and buffer addresses, or
/// `None` without them.
fn binding_device(test_name: &'static str) -> Option<TestDevice> {
    let extension = ash::nv::device_generated_commands::NAME;
    support_for(test_name, &[extension], &["deviceGeneratedCommands"])?;
    let mut request = DeviceRequest::default();
    request.extensions.push(extension);
    let features = &mut request.features;
    features.enable(|f: vk::PhysicalDeviceDeviceGeneratedCommandsFeaturesNV| {
        f.device_generated_commands(true)
    });
    features.enable(|f: vk::PhysicalDeviceVulkan12Features| f.buffer_device_address(true));
    test_device_with(test_name, &request)
}

/// A host-written buffer of `bytes` the GPU can bind by address.
fn input(test: &TestDevice, usage: vk::BufferUsageFlags, bytes: &[u8]) -> Arc<Buffer> {
    let usage = usage | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS;
    let input = buffer(test, bytes.len() as u64, usage, MemoryUsage::Upload);
    input.map().unwrap().write(0, bytes).unwrap();
    input
}

/// A triangle around `center_x`, clockwise in the order of its vertices.
fn triangle(test: &TestDevice, center_x: f32, color: [f32; 4]) -> Arc<Buffer> {
    let corners = [(-0.4, -0.5), (0.4, -0.5), (0.0, 0.5)];
    let bytes: Vec<u8> = corners
        .iter()
        .flat_map(|&(x, y)| [center_x + x, y, color[0], color[1], color[2], color[3]])
        .flat_map(f32::to_ne_bytes)
        .collect();
    input(test, vk::BufferUsageFlags::VERTEX_BUFFER, &bytes)
}

fn layout(test: &TestDevice) -> Arc<IndirectCommandsLayout> {
    let token = |kind, offset| Token {
        kind,
        stream: 0,
        offset,
    };
    let tokens = [
        token(
            TokenKind::IndexBuffer {
                index_types: &[vk::IndexType::UINT16, vk::IndexType::UINT32],
                values: &[R16_UINT, R32_UINT],
            },
            0,
        ),
        token(
            TokenKind::VertexBuffer {
                binding: 0,
                dynamic_stride: false,
            },
            16,
        ),
        token(
            TokenKind::StateFlags(vk::IndirectStateFlagsNV::FLAG_FRONTFACE),
            32,
        ),
        token(TokenKind::DrawIndexed, 36),
    ];
    let desc = IndirectCommandsLayoutDesc {
        name: "generated binds",
        bind_point: vk::PipelineBindPoint::GRAPHICS,
        usage: Usage::empty(),
        tokens: &tokens,
        strides: &[SEQUENCE_STRIDE],
    };
    IndirectCommandsLayout::new(&test.device, &desc).unwrap()
}

/// One sequence's words, in the layout's order: draw three indices of
/// `indices`, whose type is called `index_type`, into `vertices`.
fn sequence(
    indices: &Buffer,
    index_type: u32,
    vertices: &Buffer,
    front: vk::FrontFace,
) -> [u32; 14] {
    let split = |address: u64| [address as u32, (address >> 32) as u32];
    let size = |buffer: &Buffer| u32::try_from(buffer.size()).unwrap();
    let [index_low, index_high] = split(address(indices));
    let [vertex_low, vertex_high] = split(address(vertices));
    [
        index_low,
        index_high,
        size(indices),
        index_type,
        vertex_low,
        vertex_high,
        size(vertices),
        VERTEX_STRIDE,
        u32::try_from(front.as_raw()).unwrap(),
        // Three indices, one instance, and no offsets.
        3,
        1,
        0,
        0,
        0,
    ]
}

#[test]
#[ignore = "needs a Vulkan device"]
fn sequences_bind_their_own_buffers_and_front_face() {
    let Some(test) = binding_device("sequences_bind_their_own_buffers_and_front_face") else {
        return;
    };
    let scene = TriangleScene::new(&test);
    // Culling shows only triangles whose own front face took effect.
    let pipeline = scene
        .pipeline(&test, |state| {
            state.rasterization.cull_mode = vk::CullModeFlags::BACK;
        })
        .unwrap();
    let (left, right) = (triangle(&test, -0.5, RED), triangle(&test, 0.5, BLUE));
    let index_usage = vk::BufferUsageFlags::INDEX_BUFFER;
    let clockwise: Vec<u8> = [0_u16, 1, 2].iter().flat_map(|i| i.to_ne_bytes()).collect();
    let reversed: Vec<u8> = [0_u32, 2, 1].iter().flat_map(|i| i.to_ne_bytes()).collect();
    let short_indices = input(&test, index_usage, &clockwise);
    let long_indices = input(&test, index_usage, &reversed);
    let words = [
        sequence(&short_indices, R16_UINT, &left, vk::FrontFace::CLOCKWISE),
        sequence(
            &long_indices,
            R32_UINT,
            &right,
            vk::FrontFace::COUNTER_CLOCKWISE,
        ),
    ];
    let inputs = stream(&test, words.as_flattened());
    let layout = layout(&test);
    let preprocess = preprocess_buffer(&test, &layout, Some(&pipeline), 2);
    let streams = [(&inputs, 0)];
    let commands = GeneratedCommands::new(&layout, Some(&pipeline), &streams, 2, &preprocess);
    scene.record_with(&test, &pipeline, |recorder| {
        // SAFETY: each sequence binds live buffers of three indices and
        // the three vertices they name, all dropped after the wait.
        unsafe { recorder.execute_generated_commands(&commands, false) }.unwrap();
    });
    let pixels = scene.pixels();
    let row = SIZE / 2;
    assert_eq!(pixel(&pixels, SIZE / 4, row), [255, 0, 0, 255], "left");
    assert_eq!(pixel(&pixels, SIZE * 3 / 4, row), [0, 0, 255, 255], "right");
    assert_eq!(pixel(&pixels, SIZE / 2, row), [0; 4], "between them");
    drop((inputs, preprocess, layout, short_indices, long_indices));
    drop((left, right, pipeline, scene));
    test.finish();
}

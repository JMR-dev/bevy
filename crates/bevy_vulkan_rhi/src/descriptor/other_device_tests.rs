//! Device tests that descriptor sets and pushes refuse resources, sets and
//! templates made on another device.

use alloc::sync::Arc;

use ash::vk;

use super::{
    BindingDesc, BufferBinding, DescriptorAllocator, DescriptorError, DescriptorSet,
    DescriptorUpdateTemplate, DescriptorWrite, ImageBinding, PipelineLayout, SetBacking, SetCopy,
    SetLayout, SetLayoutCache, SetLayoutDesc,
};
use crate::buffer::Buffer;
use crate::buffer_view::BufferView;
use crate::commands::CommandPool;
use crate::device::DeviceShared;
use crate::device_request::DeviceRequest;
use crate::image::{Image, ImageDesc, ImageView, ImageViewDesc};
use crate::memory::MemoryUsage;
use crate::sampler::{Sampler, SamplerCache, SamplerDesc};
use crate::test_fixture::{assert_refused, Fixture};
use crate::test_support::{test_device, test_device_offering};

const COMPUTE: vk::ShaderStageFlags = vk::ShaderStageFlags::COMPUTE;
const COMPUTE_POINT: vk::PipelineBindPoint = vk::PipelineBindPoint::COMPUTE;
const TEXEL: vk::Format = vk::Format::R8G8B8A8_UNORM;
const READ: vk::ImageLayout = vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL;

/// A resource of each kind a set of [`layout_desc`] takes, and such a set.
struct Objects {
    fixture: Fixture,
    buffer: Arc<Buffer>,
    texels: Arc<BufferView>,
    view: Arc<ImageView>,
    sampler: Arc<Sampler>,
    layout: Arc<SetLayout>,
    set: Arc<DescriptorSet>,
}

impl Objects {
    fn on(device: &Arc<DeviceShared>) -> Self {
        let fixture = Fixture::on(device);
        let usage =
            vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::UNIFORM_TEXEL_BUFFER;
        let buffer = fixture.buffer(&[0; 64], usage, MemoryUsage::Upload);
        let texels = BufferView::new(&buffer, "texels", TEXEL, 0, vk::WHOLE_SIZE).unwrap();
        let desc = ImageDesc::new("sampled", TEXEL, vk::ImageUsageFlags::SAMPLED);
        let image = Image::new(&fixture.allocator, &desc).unwrap();
        let whole = ImageViewDesc::whole(&image, vk::ImageViewType::TYPE_2D);
        let layout = set_layout(device, SetBacking::Pool);
        Self {
            fixture,
            buffer,
            texels,
            view: ImageView::new(&image, &whole).unwrap(),
            sampler: SamplerCache::new(device)
                .get(&SamplerDesc::linear())
                .unwrap(),
            set: DescriptorAllocator::new(device)
                .allocate(&layout, "set")
                .unwrap(),
            layout,
        }
    }
}

/// A buffer, a texel buffer, and an image with its sampler.
fn set_layout(device: &Arc<DeviceShared>, backing: SetBacking) -> Arc<SetLayout> {
    let binding = |number, kind| BindingDesc::new(number, kind, 1, COMPUTE);
    let desc = SetLayoutDesc {
        bindings: vec![
            binding(0, vk::DescriptorType::STORAGE_BUFFER),
            binding(1, vk::DescriptorType::UNIFORM_TEXEL_BUFFER),
            binding(2, vk::DescriptorType::COMBINED_IMAGE_SAMPLER),
        ],
        backing,
    };
    SetLayoutCache::new(device).get(&desc).unwrap()
}

/// A template entry for the storage buffer.
fn entry() -> vk::DescriptorUpdateTemplateEntry {
    vk::DescriptorUpdateTemplateEntry {
        dst_binding: 0,
        dst_array_element: 0,
        descriptor_count: 1,
        descriptor_type: vk::DescriptorType::STORAGE_BUFFER,
        offset: 0,
        stride: 0,
    }
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn sets_refuse_another_devices_resources_sets_and_templates() {
    let name = "sets_refuse_another_devices_resources_sets_and_templates";
    let Some(test) = test_device(name) else {
        return;
    };
    let own = Objects::on(&test.device);
    let foreign = Objects::on(&test.another_device());
    let buffers = [BufferBinding::whole(&foreign.buffer)];
    let image = |view, sampler| {
        [ImageBinding {
            view,
            layout: READ,
            sampler: Some(sampler),
        }]
    };
    let (their_view, their_sampler) = (
        image(&foreign.view, &own.sampler),
        image(&own.view, &foreign.sampler),
    );
    let images = |images| DescriptorWrite::Images {
        binding: 2,
        first_element: 0,
        images,
    };
    let writes = [
        DescriptorWrite::Buffers {
            binding: 0,
            first_element: 0,
            buffers: &buffers,
        },
        DescriptorWrite::TexelBuffers {
            binding: 1,
            first_element: 0,
            views: &[&foreign.texels],
        },
        images(&their_view),
        images(&their_sampler),
        DescriptorWrite::Samplers {
            binding: 2,
            first_element: 0,
            samplers: &[&foreign.sampler],
        },
    ];
    let refusals = [
        "the buffer is from another device",
        "the buffer is from another device",
        "the image is from another device",
        "the sampler is from another device",
        "the sampler is from another device",
    ];
    for (write, refusal) in writes.into_iter().zip(refusals) {
        // SAFETY: no submission uses the set.
        let written = unsafe { own.set.write(&[write]) };
        assert_refused(written, DescriptorError::Invalid(refusal));
    }
    let copy = SetCopy {
        src_binding: 0,
        src_element: 0,
        dst_binding: 0,
        dst_element: 0,
        count: 1,
    };
    // SAFETY: no submission uses either set.
    let copied = unsafe { own.set.copy_from(&foreign.set, &copy) };
    let refusal = "the source set is from another device";
    assert_refused(copied, DescriptorError::Invalid(refusal));
    let template =
        DescriptorUpdateTemplate::for_set(&foreign.layout, "foreign", &[entry()]).unwrap();
    // SAFETY: the call refuses the template before reading the data.
    let updated = unsafe { own.set.update_with_template(&template, &[0; 24]) };
    let refusal = "the set layout is from another device";
    assert_refused(updated, DescriptorError::Invalid(refusal));
    drop((template, own, foreign));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn pushes_refuse_another_devices_layouts_resources_and_templates() {
    let request = DeviceRequest {
        extensions: vec![ash::khr::push_descriptor::NAME],
        ..DeviceRequest::default()
    };
    let name = "pushes_refuse_another_devices_layouts_resources_and_templates";
    let Some(test) = test_device_offering(name, &request) else {
        return;
    };
    let another = test.another_device_with(&request);
    let (own, foreign) = (Objects::on(&test.device), Objects::on(&another));
    let [layout, their_layout] = [&test.device, &another].map(|device| {
        let pushed = set_layout(device, SetBacking::Push);
        PipelineLayout::new(device, "push", &[pushed], &[]).unwrap()
    });
    let their_template =
        DescriptorUpdateTemplate::for_push(&their_layout, COMPUTE_POINT, 0, "foreign", &[entry()])
            .unwrap();
    let (buffers, their_buffers) = (
        [BufferBinding::whole(&own.buffer)],
        [BufferBinding::whole(&foreign.buffer)],
    );
    let write = |buffers| {
        [DescriptorWrite::Buffers {
            binding: 0,
            first_element: 0,
            buffers,
        }]
    };
    let mut pool = CommandPool::new(&own.fixture.timeline, "refusals").unwrap();
    let mut recorder = pool.begin().unwrap();
    // SAFETY: the list is never submitted, and refusals record nothing.
    let (through, resource, template) = unsafe {
        (
            recorder.push_descriptor_set(COMPUTE_POINT, &their_layout, 0, &write(&buffers)),
            recorder.push_descriptor_set(COMPUTE_POINT, &layout, 0, &write(&their_buffers)),
            recorder.push_descriptor_set_with_template(&their_template, &[0; 24]),
        )
    };
    let refusal = DescriptorError::Invalid("the pipeline layout is from another device");
    assert_refused(through, refusal);
    let refusal = DescriptorError::Invalid("the buffer is from another device");
    assert_refused(resource, refusal);
    let refusal = DescriptorError::Invalid("the pipeline layout is from another device");
    assert_refused(template, refusal);
    drop(recorder.finish().unwrap());
    drop((pool, layout, own));
    drop((their_template, their_layout, foreign, another));
    test.finish();
}

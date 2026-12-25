//! Tests for reading shader interfaces and checking them against pipelines.

use alloc::vec::Vec;

use ash::vk;
use bevy_shader::ValidateShader;
use bevy_vulkan_rhi::descriptor::{BindingDesc, SetLayoutDesc};
use bevy_vulkan_rhi::device_request::baseline_features;
use bevy_vulkan_rhi::pipeline::ColorTarget;
use naga::ShaderStage::{self, Compute, Fragment, Vertex};

use crate::adapter::ShaderSupport;
use crate::interface_check::{
    check_compute, check_render, DeviceRules, InterfaceError, RenderState, SharedLayout,
};
use crate::shader_interface::{EntryInterface, ResourceType, ShaderResource, Varying};
use crate::shader_translation::{translate_spirv, wgsl_to_spirv};

const NO_LAYOUT: SharedLayout<'_> = SharedLayout {
    sets: &[],
    immediate_size: 0,
};

const UNORM: vk::Format = vk::Format::R8G8B8A8_UNORM;

/// The interface of `source`'s first entry point for `stage`.
pub(crate) fn interface(source: &str, stage: ShaderStage) -> EntryInterface {
    let mut features = baseline_features();
    features.enable_core(|f| {
        f.shader_float64(true)
            .image_cube_array(true)
            .shader_sampled_image_array_dynamic_indexing(true)
    });
    features.enable(|f: vk::PhysicalDeviceVulkan12Features| f.runtime_descriptor_array(true));
    let support = ShaderSupport::new(&features);
    let translated = wgsl_to_spirv(source, &ValidateShader::Disabled, &support).unwrap();
    let mut entries = translated.entry_points.into_iter();
    entries
        .find(|entry| entry.stage == stage)
        .unwrap()
        .interface
}

fn limits() -> vk::PhysicalDeviceLimits {
    vk::PhysicalDeviceLimits {
        max_compute_work_group_size: [128, 128, 64],
        max_compute_work_group_invocations: 256,
        max_compute_shared_memory_size: 64,
        max_vertex_output_components: 64,
        max_fragment_input_components: 32,
        max_fragment_output_attachments: 4,
        ..Default::default()
    }
}

/// A set with one binding, which every stage sees.
fn set(binding: u32, kind: vk::DescriptorType, count: u32) -> SetLayoutDesc {
    let binding = BindingDesc::new(binding, kind, count, vk::ShaderStageFlags::ALL);
    SetLayoutDesc {
        bindings: vec![binding],
        ..Default::default()
    }
}

/// What is wrong with the first resource `sets` don't fit, if any.
fn resource_problem(shader: &EntryInterface, sets: &[SetLayoutDesc]) -> Option<&'static str> {
    let layout = SharedLayout {
        sets,
        immediate_size: 0,
    };
    match check_compute(shader, layout, &limits()) {
        Ok(()) => None,
        Err(InterfaceError::Resource { problem, .. }) => Some(problem),
        Err(other) => panic!("{other}"),
    }
}

#[test]
fn only_what_an_entry_point_uses_is_in_its_interface() {
    let source = "
        struct Block { a: vec4<f32>, b: u32 }
        var<immediate> block: Block;
        var<workgroup> scratch: array<u32, 5>;
        var<workgroup> unused: array<u32, 500>;
        @group(0) @binding(3) var<storage, read_write> data: array<u32>;
        @group(1) @binding(0) var<uniform> other: vec4<f32>;
        fn helper() { data[0] = block.b + scratch[1]; }
        @compute @workgroup_size(4, 2, 1) fn main() { helper(); }
        @compute @workgroup_size(1) fn second() { _ = other; }";
    let expected = EntryInterface {
        resources: vec![ShaderResource {
            group: 0,
            binding: 3,
            kind: vk::DescriptorType::STORAGE_BUFFER,
            count: Some(1),
            ty: ResourceType::Buffer {
                size: 4,
                written: true,
            },
        }],
        push_constant_size: 20,
        workgroup_size: [4, 2, 1],
        // SPIR-V before 1.4 counts variables no entry point uses, too.
        workgroup_memory: 32 + 2000,
        ..Default::default()
    };
    assert_eq!(interface(source, Compute), expected);
}

#[test]
fn each_resource_has_its_descriptor_type() {
    let source = "enable wgpu_binding_array;
        @group(0) @binding(0) var<uniform> uniforms: vec4<f32>;
        @group(0) @binding(1) var<storage, read> buffer: array<f32>;
        @group(0) @binding(2) var image: texture_2d<f32>;
        @group(0) @binding(3) var depth: texture_depth_2d;
        @group(0) @binding(4) var nearest: sampler;
        @group(0) @binding(5) var written: texture_storage_2d<rgba8unorm, write>;
        @group(0) @binding(6) var three: binding_array<texture_2d<f32>, 3>;
        @group(0) @binding(7) var many: binding_array<texture_2d<f32>>;
        @compute @workgroup_size(1) fn main() {
            let at = vec2<f32>(0.5, 0.5);
            var color = uniforms * buffer[0];
            color += textureSampleLevel(image, nearest, at, 0.0);
            color += textureSampleLevel(three[1], nearest, at, 0.0);
            color += textureSampleLevel(many[2], nearest, at, 0.0);
            color.x += textureLoad(depth, vec2<i32>(0, 0), 0);
            textureStore(written, vec2<i32>(0, 0), color);
        }";
    let found: Vec<_> = interface(source, Compute)
        .resources
        .iter()
        .map(|resource| (resource.kind, resource.count))
        .collect();
    let expected = [
        (vk::DescriptorType::UNIFORM_BUFFER, Some(1)),
        (vk::DescriptorType::STORAGE_BUFFER, Some(1)),
        (vk::DescriptorType::SAMPLED_IMAGE, Some(1)),
        (vk::DescriptorType::SAMPLED_IMAGE, Some(1)),
        (vk::DescriptorType::SAMPLER, Some(1)),
        (vk::DescriptorType::STORAGE_IMAGE, Some(1)),
        (vk::DescriptorType::SAMPLED_IMAGE, Some(3)),
        (vk::DescriptorType::SAMPLED_IMAGE, None),
    ];
    assert_eq!(found, expected);
}

#[test]
fn resources_must_be_in_the_layout() {
    let source = "@group(0) @binding(1) var<uniform> value: vec4<f32>;
        @compute @workgroup_size(1) fn main() { _ = value; }";
    let shader = interface(source, Compute);
    let uniform = vk::DescriptorType::UNIFORM_BUFFER;
    let dynamic = vk::DescriptorType::UNIFORM_BUFFER_DYNAMIC;
    let storage = vk::DescriptorType::STORAGE_BUFFER;
    let mut hidden = set(1, uniform, 1);
    hidden.bindings[0].stages = vk::ShaderStageFlags::FRAGMENT;
    let cases = [
        (vec![set(1, uniform, 1)], None),
        (vec![set(1, dynamic, 1)], None),
        (vec![], Some("isn't in the layout")),
        (vec![set(0, uniform, 1)], Some("isn't in the layout")),
        (
            vec![set(1, storage, 1)],
            Some("is another type of descriptor in the layout"),
        ),
        (vec![hidden], Some("isn't visible to the stage")),
    ];
    for (sets, problem) in cases {
        assert_eq!(resource_problem(&shader, &sets), problem, "{sets:?}");
    }
}

#[test]
fn arrays_must_fit_the_layouts() {
    let layout = [set(0, vk::DescriptorType::SAMPLED_IMAGE, 3)];
    let too_long = Some("is an array longer than the layout's");
    for (size, problem) in [(", 3", None), ("", None), (", 4", too_long)] {
        let source = format!(
            "enable wgpu_binding_array;
            @group(0) @binding(0) var images: binding_array<texture_2d<f32>{size}>;
            @compute @workgroup_size(1) fn main() {{
                _ = textureDimensions(images[1]);
            }}"
        );
        let shader = interface(&source, Compute);
        assert_eq!(resource_problem(&shader, &layout), problem, "{size:?}");
    }
}

#[test]
fn immediates_must_fit_the_layout() {
    let source = "var<immediate> value: vec2<u32>;
        @compute @workgroup_size(1) fn main() { _ = value; }";
    let shader = interface(source, Compute);
    let check = |immediate_size| {
        let layout = SharedLayout {
            immediate_size,
            ..NO_LAYOUT
        };
        check_compute(&shader, layout, &limits())
    };
    assert_eq!(check(8), Ok(()));
    let refused = InterfaceError::Immediates {
        stage: Compute,
        used: 8,
        given: 4,
    };
    assert_eq!(check(4), Err(refused));
}

/// Moves the member at `index` of the struct called `name` to `offset`, and
/// sizes the struct as naga does when its additions wrap.
fn move_member(module: &mut naga::Module, name: &str, index: usize, offset: u32) {
    let (handle, ty) = module
        .types
        .iter()
        .find(|(_, ty)| ty.name.as_deref() == Some(name))
        .unwrap();
    let mut ty = ty.clone();
    let naga::TypeInner::Struct { members, span } = &mut ty.inner else {
        panic!("{name} isn't a struct");
    };
    members[index].offset = offset;
    let size = module.types[members[index].ty].inner.size(module.to_ctx());
    *span = offset.wrapping_add(size);
    module.types.replace(handle, ty);
}

#[test]
fn immediates_past_32_bits_do_not_count_as_none() {
    let source = "struct Inner { a: vec4<u32>, b: vec4<u32> }
        struct Push { inner: Inner }
        var<immediate> push: Push;
        @compute @workgroup_size(1) fn main() { _ = push.inner.a; }";
    let mut module = naga::front::wgsl::parse_str(source).unwrap();
    let info = naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::IMMEDIATES,
    )
    .validate(&module)
    .unwrap();
    // naga refuses these offsets itself where it checks for overflow.
    move_member(&mut module, "Inner", 1, 0_u32.wrapping_sub(4096 + 16));
    move_member(&mut module, "Push", 0, 4096);
    let shader = EntryInterface::of(&module, &info, 0);
    let refused = InterfaceError::Immediates {
        stage: Compute,
        used: u32::MAX,
        given: 0,
    };
    let checked = check_compute(&shader, NO_LAYOUT, &limits());
    assert_eq!(checked, Err(refused));
}

#[test]
fn workgroups_must_fit_the_device() {
    let cases = [
        ("128, 2, 1", 16, None),
        ("129, 1, 1", 16, Some("width")),
        ("1, 129, 1", 16, Some("height")),
        ("1, 1, 65", 16, Some("depth")),
        ("128, 3, 1", 16, Some("number of invocations")),
        ("1, 1, 1", 17, Some("memory in bytes")),
    ];
    for (size, words, over) in cases {
        let source = format!(
            "var<workgroup> scratch: array<u32, {words}>;
            @compute @workgroup_size({size}) fn main() {{ scratch[0] = 1u; }}"
        );
        let checked = check_compute(&interface(&source, Compute), NO_LAYOUT, &limits());
        let found = checked.err().map(|error| match error {
            InterfaceError::Workgroup { what, .. } => what,
            other => panic!("{other}"),
        });
        assert_eq!(found, over, "{size}, {words} words");
    }
}

#[test]
fn workgroup_memory_is_laid_out_like_a_buffer() {
    let cases = [
        ("var<workgroup> a: u32; var<workgroup> b: atomic<u32>;", 32),
        ("var<workgroup> a: array<bool, 5>;", 32),
        ("var<workgroup> a: array<vec2<bool>, 5>;", 48),
        ("var<workgroup> a: array<vec3<f32>, 3>;", 48),
        ("var<workgroup> a: mat2x3<f32>;", 32),
        ("var<workgroup> a: u32; var<workgroup> b: vec3<f64>;", 64),
        (
            "struct S { a: vec3<f32>, b: bool, c: vec3<f32> } var<workgroup> a: array<S, 2>;",
            64,
        ),
        (
            "struct S { a: bool, @size(400) b: bool } var<workgroup> a: S;",
            16,
        ),
    ];
    for (variables, bytes) in cases {
        let source = format!(
            "enable wgpu_f64; {variables}
            @compute @workgroup_size(1) fn main() {{ _ = &a; }}"
        );
        let memory = interface(&source, Compute).workgroup_memory;
        assert_eq!(memory, bytes, "{variables}");
    }
}

/// SPIR-V files can give an array in workgroup memory any stride, which
/// drivers ignore.
#[test]
fn workgroup_memory_ignores_strides() {
    const OP_DECORATE: u32 = (4 << 16) | 71;
    const ARRAY_STRIDE: u32 = 6;
    let source = "var<workgroup> scratch: array<u32, 1000>;
        @compute @workgroup_size(1) fn main() { scratch[0] = 1u; }";
    let support = ShaderSupport::new(&baseline_features());
    let translated = wgsl_to_spirv(source, &ValidateShader::Disabled, &support);
    let mut words = translated.unwrap().words;
    let decoration = words
        .windows(4)
        .position(|words| matches!(words, [OP_DECORATE, _, ARRAY_STRIDE, 4]))
        .unwrap();
    words[decoration + 3] = 1;
    let bytes: Vec<u8> = words.iter().flat_map(|word| word.to_le_bytes()).collect();
    let translated = translate_spirv(&bytes, &ValidateShader::Disabled, &support).unwrap();
    assert_eq!(translated.entry_points[0].interface.workgroup_memory, 4000);
}

/// The state to check shaders against; no vertex buffers and a plain target
/// unless a test sets its own.
struct State {
    attributes: Vec<vk::VertexInputAttributeDescription>,
    target: vk::Format,
    alpha_to_coverage: bool,
    narrower_inputs: bool,
}

impl Default for State {
    fn default() -> Self {
        Self {
            attributes: Vec::new(),
            target: UNORM,
            alpha_to_coverage: false,
            narrower_inputs: false,
        }
    }
}

impl State {
    /// Checks a vertex shader and maybe a fragment shader.
    fn check(
        &self,
        vertex: &EntryInterface,
        fragment: Option<&EntryInterface>,
    ) -> Result<(), InterfaceError> {
        let state = RenderState {
            attributes: &self.attributes,
            colors: &[ColorTarget::new(self.target)],
            alpha_to_coverage: self.alpha_to_coverage,
        };
        let device = DeviceRules {
            limits: &limits(),
            narrower_inputs: self.narrower_inputs,
        };
        check_render(vertex, fragment, NO_LAYOUT, &state, &device)
    }

    /// The stage, location and problem of what doesn't fit in `source`'s
    /// vertex and fragment shaders, if anything.
    fn problem(&self, source: &str) -> Option<(ShaderStage, u32, &'static str)> {
        let (vertex, fragment) = (interface(source, Vertex), interface(source, Fragment));
        let checked = self.check(&vertex, Some(&fragment));
        checked.err().map(|error| match error {
            InterfaceError::Location {
                stage,
                location,
                problem,
                ..
            } => (stage, location, problem),
            other => panic!("{other}"),
        })
    }
}

#[test]
fn vertex_inputs_must_be_in_the_vertex_buffers() {
    let missing = Some("isn't in the vertex buffers");
    let another = Some("is another type of number in the vertex buffers");
    let cases = [
        ("vec3<f32>", 1, vk::Format::R32G32B32_SFLOAT, None),
        // Missing components get defaults.
        ("vec4<f32>", 1, vk::Format::R8G8_UNORM, None),
        ("vec2<u32>", 1, vk::Format::R16G16_UINT, None),
        ("vec3<f32>", 0, vk::Format::R32G32B32_SFLOAT, missing),
        ("vec2<u32>", 1, vk::Format::R16G16_SINT, another),
        ("f32", 1, vk::Format::R32_UINT, another),
        // 64-bit numbers convert to nothing else, and have no defaults.
        ("vec2<f64>", 1, vk::Format::R64G64_SFLOAT, None),
        ("vec2<f64>", 1, vk::Format::R64_SFLOAT, another),
        ("f64", 1, vk::Format::R32_SFLOAT, another),
        ("f32", 1, vk::Format::R64_SFLOAT, another),
    ];
    for (ty, location, format, problem) in cases {
        let source = format!(
            "enable wgpu_f64;
            @vertex fn vertex(@location(1) x: {ty}) -> @builtin(position) vec4<f32> {{
                return vec4<f32>();
            }}
            @fragment fn fragment() {{}}"
        );
        let attribute = vk::VertexInputAttributeDescription {
            location,
            format,
            ..Default::default()
        };
        let state = State {
            attributes: vec![attribute],
            ..State::default()
        };
        let expected = problem.map(|problem| (Vertex, 1, problem));
        assert_eq!(state.problem(&source), expected, "{ty} from {format:?}");
    }
}

/// A vertex shader that writes a `written` at location `out`, and a
/// fragment shader that reads a `read` at location `into`.
fn passing(written: &str, out: u32, read: &str, into: u32) -> String {
    format!(
        "enable wgpu_f64;
        struct Out {{
            @builtin(position) position: vec4<f32>,
            @location({out}) @interpolate(flat) value: {written},
        }}
        @vertex fn vertex() -> Out {{ return Out(); }}
        @fragment fn fragment(@location({into}) @interpolate(flat) value: {read}) {{}}"
    )
}

#[test]
fn fragment_inputs_must_be_written_by_the_vertex_shader() {
    let another = Some((Fragment, 2, "is another type in the vertex shader"));
    let missing = Some((Fragment, 2, "isn't written by the vertex shader"));
    let cases = [
        ("vec2<f32>", 2, "vec2<f32>", false, None),
        ("vec2<f32>", 1, "vec2<f32>", false, missing),
        ("vec2<u32>", 2, "vec2<f32>", true, another),
        ("vec2<f32>", 2, "vec3<f32>", true, another),
        // Reading part of a vector takes maintenance4, and a scalar isn't
        // part of one.
        ("vec4<f32>", 2, "vec2<f32>", true, None),
        ("vec4<f32>", 2, "vec2<f32>", false, another),
        ("vec4<f32>", 2, "f32", true, another),
    ];
    for (written, out, read, narrower_inputs, problem) in cases {
        let state = State {
            narrower_inputs,
            ..State::default()
        };
        let found = state.problem(&passing(written, out, read, 2));
        assert_eq!(found, problem, "{read} from {written} at {out}");
    }
}

#[test]
fn locations_must_be_within_the_device_limits() {
    let state = State::default();
    let problem = "is past the device's last one";
    assert_eq!(state.problem(&passing("f32", 7, "f32", 7)), None);
    let vertex = state.problem(&passing("f32", 16, "f32", 7));
    assert_eq!(vertex, Some((Vertex, 16, problem)));
    let fragment = state.problem(&passing("f32", 8, "f32", 8));
    assert_eq!(fragment, Some((Fragment, 8, problem)));
    // More than two 64-bit components take two locations.
    let doubles = |ty: &str, at: u32| state.problem(&passing(ty, at, ty, at));
    assert_eq!(doubles("vec2<f64>", 7), None);
    assert_eq!(doubles("vec3<f64>", 6), None);
    assert_eq!(doubles("vec3<f64>", 7), Some((Fragment, 7, problem)));

    for (location, expected) in [(3, None), (4, Some((Fragment, 4, problem)))] {
        let source = format!(
            "@vertex fn vertex() -> @builtin(position) vec4<f32> {{ return vec4<f32>(); }}
            @fragment fn fragment() -> @location({location}) vec4<f32> {{
                return vec4<f32>();
            }}"
        );
        assert_eq!(state.problem(&source), expected);
    }
}

#[test]
fn fragment_outputs_must_fit_their_targets() {
    let uint = vk::Format::R8G8B8A8_UINT;
    let another = Some("is another type of number in the color target");
    let no_alpha = Some("has no alpha for alpha to coverage");
    let cases = [
        ("vec4<f32>", UNORM, false, None),
        ("vec4<u32>", uint, false, None),
        ("vec4<f32>", uint, false, another),
        ("vec4<i32>", uint, false, another),
        // Nothing is written where there is no target.
        ("vec4<u32>", vk::Format::UNDEFINED, false, None),
        ("vec4<f32>", UNORM, true, None),
        ("vec3<f32>", UNORM, true, no_alpha),
    ];
    for (ty, target, alpha_to_coverage, problem) in cases {
        let source = format!(
            "@vertex fn vertex() -> @builtin(position) vec4<f32> {{ return vec4<f32>(); }}
            @fragment fn fragment() -> @location(0) {ty} {{ return {ty}(); }}"
        );
        let state = State {
            target,
            alpha_to_coverage,
            ..State::default()
        };
        let expected = problem.map(|problem| (Fragment, 0, problem));
        assert_eq!(state.problem(&source), expected, "{ty} to {target:?}");
    }
}

/// naga gives both blend sources one type, so this is about a shader it
/// would refuse: only the first source's alpha gives coverage.
#[test]
fn the_second_blend_source_has_no_alpha_for_coverage() {
    let vertex = interface(
        "@vertex fn vertex() -> @builtin(position) vec4<f32> { return vec4<f32>(); }",
        Vertex,
    );
    let output = |components, source| Varying {
        location: 0,
        scalar: naga::Scalar::F32,
        components,
        blend_source: Some(source),
    };
    let state = State {
        alpha_to_coverage: true,
        ..State::default()
    };
    let check = |first, second| {
        let fragment = EntryInterface {
            outputs: vec![output(first, 0), output(second, 1)],
            ..Default::default()
        };
        state.check(&vertex, Some(&fragment))
    };
    assert_eq!(check(4, 3), Ok(()));
    let refused = InterfaceError::Location {
        stage: Fragment,
        direction: "output",
        location: 0,
        problem: "has no alpha for alpha to coverage",
    };
    assert_eq!(check(3, 4), Err(refused));
}

#[test]
fn both_render_shaders_must_fit_the_layout() {
    let source = |vertex: &str, fragment: &str| {
        format!(
            "@group(0) @binding(0) var<uniform> value: vec4<f32>;
            @vertex fn vertex() -> @builtin(position) vec4<f32> {{ {vertex} return vec4<f32>(); }}
            @fragment fn fragment() {{ {fragment} }}"
        )
    };
    let uses = "_ = value;";
    for (stage, source) in [(Vertex, source(uses, "")), (Fragment, source("", uses))] {
        let (vertex, fragment) = (interface(&source, Vertex), interface(&source, Fragment));
        let refused = InterfaceError::Resource {
            stage,
            group: 0,
            binding: 0,
            problem: "isn't in the layout",
        };
        let checked = State::default().check(&vertex, Some(&fragment));
        assert_eq!(checked, Err(refused));
    }
}

#[test]
fn a_vertex_shader_can_stand_alone() {
    let source = "@vertex fn vertex() -> @builtin(position) vec4<f32> { return vec4<f32>(); }";
    let state = State {
        alpha_to_coverage: true,
        ..State::default()
    };
    assert_eq!(state.check(&interface(source, Vertex), None), Ok(()));
}

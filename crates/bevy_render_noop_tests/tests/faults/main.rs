//! Plants one fault of each kind that the renderer tests are for, and checks
//! that it is reported, in the frame that it happens in.
//!
//! Without these, a renderer test that passes could mean that nothing was checked.
//!
//! This file has the faults of shaders, pipelines and the device. Those of
//! cameras and draws are in `draws.rs`, those of built-in files in
//! `assets.rs`, and those of the time before the first frame in `startup.rs`.

mod assets;
mod draws;
mod startup;

use core::{mem, time::Duration};

use bevy_app::App;
use bevy_asset::{uuid_handle, Asset, Assets, Handle};
use bevy_camera::Camera3d;
use bevy_color::LinearRgba;
use bevy_ecs::{
    resource::Resource,
    schedule::IntoScheduleConfigs,
    system::{Local, Res, ResMut},
};
use bevy_mesh::{Mesh, Mesh3d};
use bevy_pbr::{Material, MaterialPlugin, MeshMaterial3d};
use bevy_reflect::TypePath;
use bevy_render::{
    render_resource::{
        AsBindGroup, BufferDescriptor, BufferUsages, ComputePipelineDescriptor, Extent3d,
        PipelineCache, PollType, TextureDescriptor, TextureDimension, TextureFormat, TextureUsages,
    },
    renderer::{RenderContext, RenderDevice, RenderGraph, RenderGraphSystems},
    Render, RenderApp, RenderSystems,
};
use bevy_render_noop_tests::{Problem, RenderTestApp};
use bevy_shader::{Shader, ShaderRef};
use bevy_shape::Cuboid;

/// Reads a field that the vertex stage doesn't pass on.
const UNKNOWN_FIELD_SHADER: Handle<Shader> = uuid_handle!("5a4c8d2e-3f61-4b7a-9c05-d1e2f3a4b5c6");
const UNKNOWN_FIELD_SOURCE: &str = "
import bevy_pbr::render::forward_io::VertexOutput;

@fragment
fn fragment(mesh: VertexOutput) -> @location(0) vec4<f32> {
    return mesh.no_such_field;
}
";

/// Declares a texture where the material's bind group has a uniform.
const WRONG_BINDING_SHADER: Handle<Shader> = uuid_handle!("6b5d9e3f-4a72-4c8b-8d16-e2f3a4b5c6d7");
const WRONG_BINDING_SOURCE: &str = "
import bevy_pbr::render::forward_io::VertexOutput;

@group(constants::MATERIAL_BIND_GROUP) @binding(0) var color_texture: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var color_sampler: sampler;

@fragment
fn fragment(mesh: VertexOutput) -> @location(0) vec4<f32> {
    return textureSample(color_texture, color_sampler, mesh.uv);
}
";

#[derive(Asset, TypePath, AsBindGroup, Clone, Default)]
struct UnknownFieldMaterial {
    #[uniform(0)]
    color: LinearRgba,
}

impl Material for UnknownFieldMaterial {
    fn fragment_shader() -> ShaderRef {
        UNKNOWN_FIELD_SHADER.into()
    }
}

#[derive(Asset, TypePath, AsBindGroup, Clone, Default)]
struct WrongBindingMaterial {
    #[uniform(0)]
    color: LinearRgba,
}

impl Material for WrongBindingMaterial {
    fn fragment_shader() -> ShaderRef {
        WRONG_BINDING_SHADER.into()
    }
}

/// Names a shader that is never added.
const MISSING_SHADER: Handle<Shader> = uuid_handle!("7c6eaf40-5b83-4d9c-9e27-f3a4b5c6d7e8");

/// More frames than a mesh and its material need to reach the pipeline cache.
const FRAMES_UNTIL_THE_PIPELINE_IS_ASKED_FOR: usize = 10;

#[derive(Asset, TypePath, AsBindGroup, Clone, Default)]
struct MissingShaderMaterial {
    #[uniform(0)]
    color: LinearRgba,
}

impl Material for MissingShaderMaterial {
    fn fragment_shader() -> ShaderRef {
        MISSING_SHADER.into()
    }
}

/// An app that draws one cube with the material. Its fragment shader is
/// `source`, or missing.
fn app_with_material<M: Material + Default>(
    shader: Handle<Shader>,
    source: Option<&'static str>,
) -> RenderTestApp
where
    M::Data: PartialEq + Eq + core::hash::Hash + Clone,
{
    let mut app = RenderTestApp::with_setup(|app: &mut App| {
        app.add_plugins(MaterialPlugin::<M>::default());
    });
    let target = app.render_target();
    let world = app.main_world_mut();
    if let Some(source) = source {
        let mut shaders = world.resource_mut::<Assets<Shader>>();
        let added = shaders.insert(&shader, Shader::from_wesl(source, file!()));
        added.expect("an id that is made up of a UUID is always valid");
    }
    let mesh = world.resource_mut::<Assets<Mesh>>().add(Cuboid::default());
    let material = world.resource_mut::<Assets<M>>().add(M::default());
    world.spawn((Mesh3d(mesh), MeshMaterial3d(material)));
    world.spawn((Camera3d::default(), target));
    app
}

#[test]
fn a_shader_that_does_not_compile_fails_its_pipeline() {
    let source = Some(UNKNOWN_FIELD_SOURCE);
    let mut app = app_with_material::<UnknownFieldMaterial>(UNKNOWN_FIELD_SHADER, source);

    let failure = app
        .try_settle()
        .expect_err("the fragment shader is invalid");

    // `wgpu` keeps the compiler's message to itself, so the failure names the
    // pipeline and its shaders and not the field.
    assert!(
        failure.has_pipeline_error("opaque_mesh_pipeline", "Could not create shader module"),
        "the failure should name the pipeline: {failure}"
    );
    let shader = format!("fragment: {:?}", UNKNOWN_FIELD_SHADER.id());
    assert!(
        failure.to_string().contains(&shader),
        "the failure should name the shader: {failure}"
    );
}

#[test]
fn a_shader_that_does_not_fit_its_bind_group_layout_is_a_wgpu_error() {
    let source = Some(WRONG_BINDING_SOURCE);
    let mut app = app_with_material::<WrongBindingMaterial>(WRONG_BINDING_SHADER, source);

    let failure = app
        .try_settle()
        .expect_err("the shader's bindings don't match the layout");

    assert!(
        failure.has_wgpu_error("binding"),
        "the failure should be about a binding: {failure}"
    );
}

#[test]
fn a_pipeline_that_never_gets_its_shader_is_reported_and_not_waited_for_forever() {
    let mut app = app_with_material::<MissingShaderMaterial>(MISSING_SHADER, None);
    let is_waiting_for_the_pipeline = |problem: &Problem| {
        matches!(problem, Problem::StillWaiting(names)
            if names.iter().any(|name| name.contains("opaque_mesh_pipeline")))
    };

    // Without patience, each call runs one frame and says what it waits for.
    // The pipeline is asked for in one of the first frames and never gets ready.
    let failures: Vec<_> = (0..FRAMES_UNTIL_THE_PIPELINE_IS_ASKED_FOR)
        .map(|_| app.try_settle_within(Duration::ZERO))
        .collect();

    let last = failures.last().expect("several frames ran");
    let failure = last
        .as_ref()
        .expect_err("the fragment shader doesn't exist");
    assert!(
        failure.0.iter().any(is_waiting_for_the_pipeline),
        "the failure should name the pipeline that waits: {failure}"
    );
    assert!(
        failures.iter().all(Result::is_err),
        "a call settled: {failures:?}"
    );
}

/// A compute shader that does nothing.
const IDLE_SHADER: Handle<Shader> = uuid_handle!("8d7fb051-6c94-4ead-af38-a4b5c6d7e8f9");
const IDLE_SOURCE: &str = "
@compute @workgroup_size(1)
fn main() {}
";

/// Whether `ask_for_one_more_pipeline` is switched on.
#[derive(Resource, Default)]
struct KeepAsking(bool);

/// Asks for one more pipeline in every frame. Each is created in its frame,
/// so nothing ever waits, and the renderer never gets quiet either.
fn ask_for_one_more_pipeline(
    keep_asking: Res<KeepAsking>,
    cache: Res<PipelineCache>,
    mut asked: Local<usize>,
) {
    if !keep_asking.0 {
        return;
    }
    *asked += 1;
    cache.queue_compute_pipeline(ComputePipelineDescriptor {
        label: Some(format!("planted pipeline {}", *asked).into()),
        shader: IDLE_SHADER,
        entry_point: Some("main".into()),
        ..Default::default()
    });
}

#[test]
fn pipelines_that_never_stop_coming_are_the_reason_when_patience_runs_out() {
    let mut app = RenderTestApp::with_setup(|app: &mut App| {
        app.sub_app_mut(RenderApp)
            .init_resource::<KeepAsking>()
            .add_systems(
                Render,
                ask_for_one_more_pipeline.in_set(RenderSystems::Queue),
            );
    });
    let mut shaders = app.main_world_mut().resource_mut::<Assets<Shader>>();
    let added = shaders.insert(&IDLE_SHADER, Shader::from_wgsl(IDLE_SOURCE, file!()));
    added.expect("an id that is made up of a UUID is always valid");
    // First the built-in shaders and pipelines get ready, so that nothing waits.
    app.settle();

    app.render_world_mut().resource_mut::<KeepAsking>().0 = true;
    // Without patience, each call runs one frame and says why it isn't enough.
    let pipelines: Vec<usize> = (0..3)
        .map(|_| pipelines_of_a_renderer_that_is_not_quiet(&mut app))
        .collect();

    let grows = pipelines.windows(2).all(|pair| pair[0] < pair[1]);
    assert!(
        grows,
        "every frame should have brought a pipeline: {pipelines:?}"
    );
}

/// Runs one frame without patience, and returns the number of pipelines that
/// the failure gives as the reason.
///
/// # Panics
///
/// If the failure is anything else than "nothing waits, but it isn't quiet".
fn pipelines_of_a_renderer_that_is_not_quiet(app: &mut RenderTestApp) -> usize {
    let failure = app
        .try_settle_within(Duration::ZERO)
        .expect_err("one frame can't settle a renderer");
    match failure.0.as_slice() {
        [Problem::NotQuiet { pipelines, .. }] => *pipelines,
        _ => panic!("the failure should say that nothing waits: {failure}"),
    }
}

/// Set by a test in the frame in which a system should misuse `wgpu`.
#[derive(Resource, Default)]
struct Planted(bool);

/// A texture that `wgpu` refuses, since it is no pixel wide.
fn texture_without_size() -> TextureDescriptor<'static> {
    TextureDescriptor {
        label: Some("planted texture"),
        size: Extent3d {
            width: 0,
            height: 0,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: TextureDimension::D2,
        format: TextureFormat::Rgba8Unorm,
        usage: TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
        texture_binding_view_dimension: None,
    }
}

fn create_texture_without_size(mut planted: ResMut<Planted>, device: Res<RenderDevice>) {
    if !mem::take(&mut planted.0) {
        return;
    }
    device.create_texture(&texture_without_size());
}

fn copy_past_the_end_of_a_buffer(mut planted: ResMut<Planted>, mut context: RenderContext) {
    if !mem::take(&mut planted.0) {
        return;
    }
    let device = context.render_device().clone();
    let buffer = |label| {
        device.create_buffer(&BufferDescriptor {
            label: Some(label),
            size: 8,
            usage: BufferUsages::COPY_SRC | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    };
    let (source, destination) = (buffer("planted source"), buffer("planted destination"));
    context
        .command_encoder()
        .copy_buffer_to_buffer(&source, 0, &destination, 0, 64);
}

/// Runs a clean frame, then one with the fault, then a clean one again.
fn assert_reported_in_its_own_frame(mut app: RenderTestApp, expected: &str) {
    app.try_frame().expect("nothing is planted yet");

    app.render_world_mut().resource_mut::<Planted>().0 = true;
    let failure = app
        .try_frame()
        .expect_err("the fault is planted in this frame");
    assert!(
        failure.has_wgpu_error(expected),
        "unexpected failure: {failure}"
    );

    app.try_frame()
        .expect("the fault was in the frame before, and rendering goes on");
}

#[test]
fn a_wgpu_error_is_reported_in_the_frame_that_caused_it() {
    let app = RenderTestApp::with_setup(|app: &mut App| {
        app.sub_app_mut(RenderApp)
            .init_resource::<Planted>()
            .add_systems(
                Render,
                create_texture_without_size.in_set(RenderSystems::Prepare),
            );
    });

    assert_reported_in_its_own_frame(app, "planted texture");
}

#[test]
fn an_error_in_a_recorded_command_is_reported_in_the_frame_that_recorded_it() {
    let app = RenderTestApp::with_setup(|app: &mut App| {
        app.sub_app_mut(RenderApp)
            .init_resource::<Planted>()
            .add_systems(
                RenderGraph,
                copy_past_the_end_of_a_buffer.in_set(RenderGraphSystems::Render),
            );
    });

    assert_reported_in_its_own_frame(app, "overrunning the bounds of the Source buffer");
}

#[test]
fn a_renderer_that_stopped_is_reported() {
    let mut app = RenderTestApp::new();
    app.try_frame().expect("the device is still there");
    let device = app.main_world().resource::<RenderDevice>().clone();
    device.wgpu_device().destroy();
    // `wgpu` tells Bevy about the loss when the device is next polled. Bevy
    // reads that at the start of a frame and renders no more from then on.
    let _ = device.poll(PollType::Poll);

    let failure = app.try_frame().expect_err("the device is gone");

    assert!(
        failure.0.contains(&Problem::NotRendered),
        "the frame should say that nothing was rendered: {failure}"
    );
    assert!(
        failure
            .0
            .iter()
            .any(|problem| matches!(problem, Problem::Exit(_))),
        "the frame should say that Bevy gave up: {failure}"
    );
}

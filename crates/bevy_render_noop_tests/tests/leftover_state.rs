//! Checks that a feature taken off a camera leaves nothing behind in the render world.
//!
//! The render world keeps its entities between frames. When a component is
//! removed in the main world, the render entity loses only what the
//! component's `SyncComponent::Target` names. Whatever later systems derived
//! from it stays unless someone lists it: pipeline ids, bind groups, textures.
//! What stays keeps its memory until the camera is despawned, and a pass that
//! asks only for what stayed keeps drawing the effect.
//!
//! So a camera that had a feature and lost it must look, in the render world,
//! like a camera that never had it. The leftovers that upstream has today are
//! listed with each feature. A new one fails the test, and so does a listed
//! one that is gone.
//!
//! The camera that never had the feature is a copy of the first one, made
//! after the feature was removed, so that the two differ in nothing else. That
//! comparison hides one kind of leftover. A component can require others, and
//! a system can add more for it. Removing the component leaves those on the
//! camera in the main world. The copy gets them too, and with them everything
//! that the render world makes of them. So the camera is also compared with
//! itself before it had the feature, and what stays for that reason is listed
//! with each feature as kept.
//!
//! Not covered: `AtmosphereEnvironmentMapLight`, because the atmosphere
//! plugin doesn't load on the noop backend (see `DeviceProfile`). It works
//! through `GeneratedEnvironmentMapLight`, whose prepare systems put
//! `IntermediateTextures` and `GeneratorBindGroups` on the view, and whose
//! `Target` names neither. So by the code both stay behind.

extern crate alloc;

use alloc::collections::BTreeSet;

use bevy_anti_alias::{
    contrast_adaptive_sharpening::ContrastAdaptiveSharpening, fxaa::Fxaa, smaa::Smaa,
    taa::TemporalAntiAliasing,
};
use bevy_camera::Camera3d;
use bevy_core_pipeline::{
    oit::OrderIndependentTransparencySettings,
    prepass::{DeferredPrepass, DepthPrepass, MotionVectorPrepass, NormalPrepass},
};
use bevy_ecs::{bundle::Bundle, entity::Entity, world::EntityWorldMut};
use bevy_pbr::{
    ContactShadows, DistanceFog, ScreenSpaceAmbientOcclusion, ScreenSpaceReflections,
    ScreenSpaceTransmission,
};
use bevy_post_process::{
    auto_exposure::AutoExposure,
    bloom::Bloom,
    dof::DepthOfField,
    effect_stack::{ChromaticAberration, LensDistortion, Vignette},
    motion_blur::MotionBlur,
};
use bevy_render::view::Msaa;
use bevy_render_noop_tests::RenderTestApp;

/// Something that a camera has while a component is on it.
struct Feature {
    name: &'static str,
    insert: fn(&mut EntityWorldMut),
    remove: fn(&mut EntityWorldMut),
    /// The components that are known to stay on the render entity.
    leftovers: &'static [&'static str],
    /// Why they stay.
    why: &'static str,
    /// The components that stay on the render entity because the main world
    /// keeps what came to the camera with the feature: what the feature's
    /// component requires, and what a system added for it.
    kept_through_main_world: &'static [&'static str],
}

impl Feature {
    /// A feature that the bundle switches on and that should leave nothing behind.
    fn clean<B: Bundle + Default>(name: &'static str) -> Self {
        Self::leaving::<B>(name, &[], "")
    }

    /// A feature that the bundle switches on and that leaves `leftovers` behind.
    fn leaving<B: Bundle + Default>(
        name: &'static str,
        leftovers: &'static [&'static str],
        why: &'static str,
    ) -> Self {
        Self {
            name,
            insert: |camera| {
                camera.insert(B::default());
            },
            remove: |camera| {
                camera.remove::<B>();
            },
            leftovers,
            why,
            kept_through_main_world: &[],
        }
    }

    /// Names what stays because the main world keeps what came with the feature.
    fn keeping(mut self, kept_through_main_world: &'static [&'static str]) -> Self {
        self.kept_through_main_world = kept_through_main_world;
        self
    }
}

const ONLY_SOURCE_IS_REMOVED: &str = "The component's `Target` doesn't name what its prepare \
    systems add. The pass also asks for the component itself, so it no longer runs.";

/// What `bevy_post_process` and `bevy_anti_alias` put on a camera.
fn effects() -> Vec<Feature> {
    vec![
        Feature::leaving::<Bloom>(
            "Bloom",
            &[
                "BloomBindGroups",
                "BloomDownsamplingPipelineIds",
                "BloomTexture",
                "DynamicUniformIndex<BloomUniforms>",
                "Hdr",
                "UpsamplingPipelineIds",
            ],
            "Its `Target` names only itself and its uniforms, so the texture and the bind \
            groups stay alive. `Hdr` stays because the render world's copy of `Bloom` \
            requires it, and nothing takes a required component back.",
        ),
        Feature::leaving::<DepthOfField>(
            "DepthOfField",
            &[
                "DynamicUniformIndex<DepthOfFieldUniform>",
                "TonemappingPass",
            ],
            "Its `Target` doesn't name the index of its uniform, nor `TonemappingPass`, \
            which the render world's copy of `DepthOfField` requires.",
        ),
        Feature::leaving::<MotionBlur>(
            "MotionBlur",
            &[
                "DynamicUniformIndex<MotionBlurUniform>",
                "MotionBlurPipelineId",
            ],
            ONLY_SOURCE_IS_REMOVED,
        )
        .keeping(&[
            "BackgroundMotionVectorsBindGroup",
            "BackgroundMotionVectorsPipelineId",
            "MotionVectorPrepass",
            "ViewPrepassTextures",
        ]),
        Feature::leaving::<ChromaticAberration>(
            "ChromaticAberration",
            &["PostProcessingUniformBufferOffsets"],
            ONLY_SOURCE_IS_REMOVED,
        ),
        Feature::leaving::<Vignette>(
            "Vignette",
            &["PostProcessingUniformBufferOffsets"],
            ONLY_SOURCE_IS_REMOVED,
        ),
        Feature::leaving::<LensDistortion>(
            "LensDistortion",
            &["PostProcessingUniformBufferOffsets"],
            ONLY_SOURCE_IS_REMOVED,
        ),
        Feature::leaving::<Fxaa>("Fxaa", &["CameraFxaaPipeline"], ONLY_SOURCE_IS_REMOVED),
        Feature::leaving::<Smaa>(
            "Smaa",
            &["SmaaInfoUniformOffset"],
            "Its `Target` names its textures, bind groups and pipelines, but not the offset \
            of its uniform. The pass asks for all of them and not for the component, so it \
            no longer runs.",
        ),
        Feature::leaving::<ContrastAdaptiveSharpening>(
            "ContrastAdaptiveSharpening",
            &["DynamicUniformIndex<CasUniform>"],
            "Its `Target` names its uniform, but not the uniform's index. The pass asks for \
            the index and for the view's pipeline, not for the component. It no longer runs, \
            because a system takes the pipeline away once the uniform is gone.",
        ),
        Feature::clean::<TemporalAntiAliasing>("TemporalAntiAliasing").keeping(&[
            "BackgroundMotionVectorsBindGroup",
            "BackgroundMotionVectorsPipelineId",
            "DepthPrepass",
            "MipBias",
            "MotionVectorPrepass",
            "PreviousTemporalJitter",
            "TemporalJitter",
            "ViewPrepassTextures",
        ]),
        Feature::leaving::<AutoExposure>(
            "AutoExposure",
            &["Hdr", "ViewAutoExposurePipeline"],
            "Its `Target` names only itself, so the pipelines that were queued for the view \
            stay. The pass asks for them and not for the component, so it still starts for \
            the view, and returns when it finds the view's buffers gone. `Hdr` stays because \
            the render world's copy of `AutoExposure` requires it, and nothing takes a \
            required component back.",
        ),
    ]
}

/// What `bevy_core_pipeline` and `bevy_pbr` put on a camera.
fn passes() -> Vec<Feature> {
    vec![
        Feature::clean::<DepthPrepass>("DepthPrepass"),
        Feature::clean::<NormalPrepass>("NormalPrepass"),
        Feature::clean::<MotionVectorPrepass>("MotionVectorPrepass"),
        Feature::leaving::<DeferredPrepass>(
            "DeferredPrepass",
            &["DeferredLightingIdDepthTexture"],
            "The texture is prepared for views with the prepass and never taken away.",
        )
        .keeping(&[
            "DynamicUniformIndex<PbrDeferredLightingDepthId>",
            "PbrDeferredLightingDepthId",
        ]),
        Feature::clean::<OrderIndependentTransparencySettings>(
            "OrderIndependentTransparencySettings",
        ),
        Feature::clean::<ScreenSpaceAmbientOcclusion>("ScreenSpaceAmbientOcclusion").keeping(&[
            "DepthPrepass",
            "NormalPrepass",
            "ViewPrepassTextures",
        ]),
        Feature::clean::<ScreenSpaceReflections>("ScreenSpaceReflections").keeping(&[
            "DeferredLightingIdDepthTexture",
            "DeferredLightingPipeline",
            "DeferredPrepass",
            "DepthPrepass",
            "DynamicUniformIndex<PbrDeferredLightingDepthId>",
            "PbrDeferredLightingDepthId",
            "ViewPrepassTextures",
        ]),
        Feature::clean::<DistanceFog>("DistanceFog"),
        Feature::clean::<ContactShadows>("ContactShadows")
            .keeping(&["DepthPrepass", "ViewPrepassTextures"]),
        Feature::clean::<ScreenSpaceTransmission>("ScreenSpaceTransmission"),
    ]
}

/// A camera without multisampling, which several of the features need.
fn spawn_camera(app: &mut RenderTestApp) -> Entity {
    let target = app.render_target();
    let camera = (Camera3d::default(), Msaa::Off, target);
    app.main_world_mut().spawn(camera).id()
}

/// Copies the camera as it is in the main world now, onto a target of its own.
/// A second camera on the same target would change how both are drawn.
fn spawn_copy(app: &mut RenderTestApp, camera: Entity) -> Entity {
    let target = app.render_target();
    let world = app.main_world_mut();
    let copy = world.entity_mut(camera).clone_and_spawn();
    world.entity_mut(copy).insert(target);
    copy
}

fn main_components(app: &RenderTestApp, entity: Entity) -> BTreeSet<String> {
    let components = app
        .main_world()
        .inspect_entity(entity)
        .expect("the camera was just spawned");
    components
        .map(|(_, component)| component.name().shortname().to_string())
        .collect()
}

/// The components of a camera's render entity at each step of a feature's life.
struct Seen {
    /// Before the camera had the feature.
    before: BTreeSet<String>,
    /// While it had the feature.
    with: BTreeSet<String>,
    /// After the feature was removed.
    after: BTreeSet<String>,
    /// Those of a copy of the camera, made after the feature was removed.
    copy: BTreeSet<String>,
    /// Whether the copy has the camera's components in the main world.
    is_copy_faithful: bool,
}

/// Puts the feature on a new camera and takes it off again.
fn observe(app: &mut RenderTestApp, feature: &Feature) -> Seen {
    let camera = spawn_camera(app);
    app.settle();
    let before = app.render_components(camera);

    (feature.insert)(&mut app.main_world_mut().entity_mut(camera));
    app.settle();
    let with = app.render_components(camera);

    (feature.remove)(&mut app.main_world_mut().entity_mut(camera));
    let copy = spawn_copy(app, camera);
    app.settle();
    let seen = Seen {
        before,
        with,
        after: app.render_components(camera),
        copy: app.render_components(copy),
        is_copy_faithful: main_components(app, camera) == main_components(app, copy),
    };

    let world = app.main_world_mut();
    world.despawn(camera);
    world.despawn(copy);
    seen
}

/// Compares what was seen with what is known about the feature.
fn complaints(feature: &Feature, seen: &Seen) -> Vec<String> {
    let Feature { name, why, .. } = feature;
    let mut complaints = Vec::new();
    if seen.with == seen.before {
        complaints.push(format!(
            "{name}: it adds nothing to the render world, so nothing is checked"
        ));
    }
    if !seen.is_copy_faithful {
        complaints.push(format!(
            "{name}: the copy differs from the camera in the main world"
        ));
    }
    for lost in seen.copy.difference(&seen.after) {
        complaints.push(format!(
            "{name}: the camera lost `{lost}`, which a fresh one has"
        ));
    }
    let left = names(seen.after.difference(&seen.copy));
    complaints.extend(list_changes(
        name,
        &left,
        feature.leftovers,
        "stays on the render entity after the feature is removed. Remove it with the \
        feature, or list it with the reason",
        &format!("is listed as left behind ({why}), which is no longer so"),
    ));
    let kept = names(seen.copy.difference(&seen.before));
    complaints.extend(list_changes(
        name,
        &kept,
        feature.kept_through_main_world,
        "stays on the render entity, and the copy has it too: the main world keeps \
        something that came with the feature, such as a required component. List it as kept",
        "is listed as kept through the main world, which is no longer so",
    ));
    complaints
}

fn names<'a>(components: impl Iterator<Item = &'a String>) -> BTreeSet<&'a str> {
    components.map(String::as_str).collect()
}

/// One line for each found name that isn't known, and for each known one
/// that wasn't found.
fn list_changes(
    feature: &str,
    found: &BTreeSet<&str>,
    known: &[&str],
    when_new: &str,
    when_gone: &str,
) -> Vec<String> {
    let new = found
        .iter()
        .filter(|found| !known.contains(found))
        .map(|found| format!("{feature}: `{found}` {when_new}"));
    let gone = known
        .iter()
        .filter(|known| !found.contains(*known))
        .map(|known| format!("{feature}: `{known}` {when_gone}"));
    new.chain(gone).collect()
}

/// Checks the features one after another in one app, each on a camera of its own.
fn assert_only_known_leftovers(features: &[Feature]) {
    let mut app = RenderTestApp::new();

    let complaints: Vec<String> = features
        .iter()
        .flat_map(|feature| complaints(feature, &observe(&mut app, feature)))
        .collect();

    assert!(complaints.is_empty(), "\n{}\n", complaints.join("\n"));
}

#[test]
fn an_effect_removed_from_a_3d_camera_leaves_only_what_is_known() {
    assert_only_known_leftovers(&effects());
}

#[test]
fn a_pass_removed_from_a_3d_camera_leaves_only_what_is_known() {
    assert_only_known_leftovers(&passes());
}

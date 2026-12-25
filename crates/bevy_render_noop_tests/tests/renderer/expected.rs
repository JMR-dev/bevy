//! The work that each scene causes in a settled frame: every label under
//! which `wgpu` encoded passes, with the number of passes, of their draws,
//! and of the instances that their direct draws have together.
//!
//! A list changes when Bevy adds, drops, renames or regroups work, which a
//! merge from upstream may do on purpose. The failing test prints the new
//! list. Before it replaces the old one, each difference needs a reason: a
//! pass that is gone, or that draws less, is what these lists exist to catch.
//!
//! A label with no draws is a pass that Bevy begins for every camera, whether
//! the scene has something for it or not. Draws with no instances are compute
//! dispatches, or indirect draws, whose counts are in a buffer on the GPU. On
//! the default device nearly all meshes are drawn that way, so there the
//! lists say that a mesh pass draws, and not how many meshes.

use bevy_render_noop_tests::PassWork;

/// The floor, the ball and the two crates are drawn in the opaque pass, the
/// box in the transparent one, and the floor once more as lines. Each mesh
/// that a light reaches is drawn to its shadow map. The materials share a
/// bind group on this device, so the meshes take two draws there.
///
/// All these draws are indirect. The crates add no draw to any of them, and
/// this list is the same without the crates: what an indirect draw draws
/// isn't seen.
pub const LIT_3D: &[PassWork<'static>] = &[
    ("bin unpacking", 8, 17, 0),
    ("clustering Z slicing pass", 1, 1, 0),
    ("clustering allocation global pass", 1, 1, 0),
    ("clustering allocation local pass", 1, 1, 0),
    ("clustering count pass", 1, 1, 0),
    ("clustering populate pass", 1, 1, 0),
    ("early_mesh_preprocessing", 8, 12, 0),
    ("early_prepass_indirect_parameters_building", 8, 19, 0),
    ("early_view_shadow_indirect_parameters_building", 4, 8, 0),
    ("late_view_shadow_indirect_parameters_building", 4, 8, 0),
    ("main_indirect_parameters_building", 1, 8, 0),
    ("main_opaque_pass_3d", 1, 2, 0),
    ("main_transparent_pass_3d", 1, 1, 0),
    ("shadow_directional_light_0_cascade_0", 1, 2, 0),
    ("shadow_directional_light_0_cascade_1", 1, 2, 0),
    ("shadow_directional_light_0_cascade_2", 1, 2, 0),
    ("shadow_directional_light_0_cascade_3", 1, 2, 0),
    ("shadow_point_light_0_+x", 1, 0, 0),
    ("shadow_point_light_0_+y", 1, 0, 0),
    ("shadow_point_light_0_+z", 1, 1, 0),
    ("shadow_point_light_0_-x", 1, 1, 0),
    ("shadow_point_light_0_-y", 1, 2, 0),
    ("shadow_point_light_0_-z", 1, 0, 0),
    ("shadow_spot_light_0", 1, 2, 0),
    ("tonemapping", 1, 1, 1),
    ("ui", 1, 0, 0),
    ("uniform allocation", 8, 17, 0),
    ("upscaling", 1, 1, 1),
    ("wireframe_3d", 1, 1, 0),
];

/// The same scene on a device that can't build its draw commands on the GPU:
/// the passes that do so are missing, and the bins are unpacked on the CPU.
/// It can't draw lines either, so the floor's wireframe is missing too. And
/// each material has a bind group of its own here, and each mesh a direct
/// draw of its own, in a shadow map too. Only the two crates share one, as a
/// batch of two instances: the opaque pass has three draws of four instances.
pub const LIT_3D_ON_A_MINIMAL_DEVICE: &[PassWork<'static>] = &[
    ("bin unpacking", 8, 0, 0),
    ("clustering Z slicing pass", 1, 1, 0),
    ("clustering allocation global pass", 1, 1, 0),
    ("clustering allocation local pass", 1, 1, 0),
    ("clustering count pass", 1, 1, 0),
    ("clustering populate pass", 1, 1, 0),
    ("early_mesh_preprocessing", 8, 11, 0),
    ("main_opaque_pass_3d", 1, 3, 4),
    ("main_transparent_pass_3d", 1, 1, 1),
    ("shadow_directional_light_0_cascade_0", 1, 4, 5),
    ("shadow_directional_light_0_cascade_1", 1, 4, 5),
    ("shadow_directional_light_0_cascade_2", 1, 4, 5),
    ("shadow_directional_light_0_cascade_3", 1, 4, 5),
    ("shadow_point_light_0_+x", 1, 0, 0),
    ("shadow_point_light_0_+y", 1, 0, 0),
    ("shadow_point_light_0_+z", 1, 1, 1),
    ("shadow_point_light_0_-x", 1, 2, 2),
    ("shadow_point_light_0_-y", 1, 4, 5),
    ("shadow_point_light_0_-z", 1, 0, 0),
    ("shadow_spot_light_0", 1, 4, 5),
    ("tonemapping", 1, 1, 1),
    ("ui", 1, 0, 0),
    ("upscaling", 1, 1, 1),
];

/// Two cameras. What both do has two passes, and each effect of the first
/// camera, and the anti-aliasing of the second, has its own.
pub const EFFECTS_3D: &[PassWork<'static>] = &[
    ("SMAA blending weight calculation pass", 1, 1, 1),
    ("SMAA edge detection pass", 1, 1, 1),
    ("SMAA neighborhood blending pass", 1, 1, 1),
    ("auto_exposure", 1, 2, 0),
    ("bin unpacking", 9, 30, 0),
    ("bloom_downsampling_first_pass", 1, 1, 1),
    ("bloom_downsampling_pass", 7, 7, 7),
    ("bloom_upsampling_final_pass", 1, 1, 1),
    ("bloom_upsampling_pass", 7, 7, 7),
    ("clustering Z slicing pass", 2, 2, 0),
    ("clustering allocation global pass", 2, 2, 0),
    ("clustering allocation local pass", 2, 2, 0),
    ("clustering count pass", 2, 2, 0),
    ("clustering populate pass", 2, 2, 0),
    ("contrast_adaptive_sharpening", 1, 1, 1),
    ("depth of field pass (horizontal Gaussian)", 1, 1, 1),
    ("depth of field pass (vertical Gaussian)", 1, 1, 1),
    ("early prepass", 1, 3, 1),
    ("early_mesh_preprocessing", 9, 22, 0),
    ("early_prepass_indirect_parameters_building", 9, 31, 0),
    ("early_view_shadow_indirect_parameters_building", 8, 16, 0),
    ("fxaa", 1, 1, 1),
    ("late_view_shadow_indirect_parameters_building", 8, 16, 0),
    ("main_indirect_parameters_building", 2, 20, 0),
    ("main_opaque_pass_3d", 2, 4, 0),
    ("main_transparent_pass_3d", 2, 2, 0),
    ("motion_blur", 1, 1, 1),
    ("postprocessing", 1, 1, 1),
    ("shadow_directional_light_0_cascade_0", 2, 4, 0),
    ("shadow_directional_light_0_cascade_1", 2, 4, 0),
    ("shadow_directional_light_0_cascade_2", 2, 4, 0),
    ("shadow_directional_light_0_cascade_3", 2, 4, 0),
    ("shadow_point_light_0_+x", 1, 0, 0),
    ("shadow_point_light_0_+y", 1, 0, 0),
    ("shadow_point_light_0_+z", 1, 1, 0),
    ("shadow_point_light_0_-x", 1, 1, 0),
    ("shadow_point_light_0_-y", 1, 2, 0),
    ("shadow_point_light_0_-z", 1, 0, 0),
    ("shadow_spot_light_0", 1, 2, 0),
    ("ssao", 1, 1, 0),
    ("ssao_preprocess_depth", 1, 1, 0),
    ("ssao_spatial_denoise", 1, 1, 0),
    ("taa", 1, 1, 1),
    ("tonemapping", 2, 2, 2),
    ("ui", 2, 0, 0),
    ("uniform allocation", 9, 30, 0),
    ("upscaling", 2, 2, 2),
    ("wireframe_3d", 2, 2, 0),
];

/// The floor, the ball and the crates are drawn in the deferred prepass and
/// lit in one draw, so the opaque pass has nothing left. The box is still
/// drawn forward.
pub const DEFERRED_3D: &[PassWork<'static>] = &[
    ("bin unpacking", 8, 17, 0),
    ("clustering Z slicing pass", 1, 1, 0),
    ("clustering allocation global pass", 1, 1, 0),
    ("clustering allocation local pass", 1, 1, 0),
    ("clustering count pass", 1, 1, 0),
    ("clustering populate pass", 1, 1, 0),
    ("copy_deferred_lighting_id", 1, 1, 1),
    ("deferred_lighting", 1, 1, 1),
    ("early deferred prepass", 1, 2, 0),
    ("early prepass", 1, 0, 0),
    ("early_mesh_preprocessing", 8, 12, 0),
    ("early_prepass_indirect_parameters_building", 8, 19, 0),
    ("early_view_shadow_indirect_parameters_building", 4, 8, 0),
    ("late_view_shadow_indirect_parameters_building", 4, 8, 0),
    ("main_indirect_parameters_building", 1, 8, 0),
    ("main_opaque_pass_3d", 1, 0, 0),
    ("main_transparent_pass_3d", 1, 1, 0),
    ("shadow_directional_light_0_cascade_0", 1, 2, 0),
    ("shadow_directional_light_0_cascade_1", 1, 2, 0),
    ("shadow_directional_light_0_cascade_2", 1, 2, 0),
    ("shadow_directional_light_0_cascade_3", 1, 2, 0),
    ("shadow_point_light_0_+x", 1, 0, 0),
    ("shadow_point_light_0_+y", 1, 0, 0),
    ("shadow_point_light_0_+z", 1, 1, 0),
    ("shadow_point_light_0_-x", 1, 1, 0),
    ("shadow_point_light_0_-y", 1, 2, 0),
    ("shadow_point_light_0_-z", 1, 0, 0),
    ("shadow_spot_light_0", 1, 2, 0),
    ("ssr", 1, 1, 1),
    ("tonemapping", 1, 1, 1),
    ("ui", 1, 0, 0),
    ("uniform allocation", 8, 17, 0),
    ("upscaling", 1, 1, 1),
    ("volumetric lighting pass", 1, 1, 1),
    ("wireframe_3d", 1, 1, 0),
];

/// One opaque shape, and three draws that are blended: the sprite, the text
/// and the other shape. Both shapes are drawn once more as lines.
pub const SHAPES_2D: &[PassWork<'static>] = &[
    ("main_opaque_pass_2d", 1, 1, 1),
    ("main_transparent_pass_2d", 1, 3, 9),
    ("tonemapping", 1, 1, 1),
    ("ui", 1, 0, 0),
    ("upscaling", 1, 1, 1),
    ("wireframe_2d", 1, 2, 2),
];

/// The panel with its border, its shadow, the text and the image.
pub const UI: &[PassWork<'static>] = &[
    ("main_opaque_pass_2d", 1, 0, 0),
    ("tonemapping", 1, 1, 1),
    ("ui", 1, 4, 4),
    ("upscaling", 1, 1, 1),
];

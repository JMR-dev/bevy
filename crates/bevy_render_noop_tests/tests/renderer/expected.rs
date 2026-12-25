//! The work that each scene causes in a settled frame: every label under
//! which `wgpu` encoded passes, with the number of passes and of their draws.
//!
//! A list changes when Bevy adds, drops, renames or regroups work, which a
//! merge from upstream may do on purpose. The failing test prints the new
//! list. Before it replaces the old one, each difference needs a reason: a
//! pass that is gone, or that draws less, is what these lists exist to catch.
//!
//! A label with no draws is a pass that Bevy begins for every camera, whether
//! the scene has something for it or not.

use bevy_render_noop_tests::PassWork;

/// The floor and the ball are drawn in the opaque pass, the box in the
/// transparent one, and the floor once more as lines. Each mesh that a light
/// reaches is drawn to its shadow map. The materials share a bind group on
/// this device, so the three meshes take two draws there.
pub const LIT_3D: &[PassWork<'static>] = &[
    ("bin unpacking", 8, 17),
    ("clustering Z slicing pass", 1, 1),
    ("clustering allocation global pass", 1, 1),
    ("clustering allocation local pass", 1, 1),
    ("clustering count pass", 1, 1),
    ("clustering populate pass", 1, 1),
    ("early_mesh_preprocessing", 8, 12),
    ("early_prepass_indirect_parameters_building", 8, 19),
    ("early_view_shadow_indirect_parameters_building", 4, 8),
    ("late_view_shadow_indirect_parameters_building", 4, 8),
    ("main_indirect_parameters_building", 1, 8),
    ("main_opaque_pass_3d", 1, 2),
    ("main_transparent_pass_3d", 1, 1),
    ("shadow_directional_light_0_cascade_0", 1, 2),
    ("shadow_directional_light_0_cascade_1", 1, 2),
    ("shadow_directional_light_0_cascade_2", 1, 2),
    ("shadow_directional_light_0_cascade_3", 1, 2),
    ("shadow_point_light_0_+x", 1, 0),
    ("shadow_point_light_0_+y", 1, 0),
    ("shadow_point_light_0_+z", 1, 1),
    ("shadow_point_light_0_-x", 1, 1),
    ("shadow_point_light_0_-y", 1, 2),
    ("shadow_point_light_0_-z", 1, 0),
    ("shadow_spot_light_0", 1, 2),
    ("tonemapping", 1, 1),
    ("ui", 1, 0),
    ("uniform allocation", 8, 17),
    ("upscaling", 1, 1),
    ("wireframe_3d", 1, 1),
];

/// The same scene on a device that can't build its draw commands on the GPU:
/// the passes that do so are missing, and the bins are unpacked on the CPU.
/// It can't draw lines either, so the floor's wireframe is missing too. And
/// each material has a bind group of its own here, and each mesh a draw of
/// its own, in a shadow map too.
pub const LIT_3D_ON_A_MINIMAL_DEVICE: &[PassWork<'static>] = &[
    ("bin unpacking", 8, 0),
    ("clustering Z slicing pass", 1, 1),
    ("clustering allocation global pass", 1, 1),
    ("clustering allocation local pass", 1, 1),
    ("clustering count pass", 1, 1),
    ("clustering populate pass", 1, 1),
    ("early_mesh_preprocessing", 8, 11),
    ("main_opaque_pass_3d", 1, 2),
    ("main_transparent_pass_3d", 1, 1),
    ("shadow_directional_light_0_cascade_0", 1, 3),
    ("shadow_directional_light_0_cascade_1", 1, 3),
    ("shadow_directional_light_0_cascade_2", 1, 3),
    ("shadow_directional_light_0_cascade_3", 1, 3),
    ("shadow_point_light_0_+x", 1, 0),
    ("shadow_point_light_0_+y", 1, 0),
    ("shadow_point_light_0_+z", 1, 1),
    ("shadow_point_light_0_-x", 1, 1),
    ("shadow_point_light_0_-y", 1, 3),
    ("shadow_point_light_0_-z", 1, 0),
    ("shadow_spot_light_0", 1, 3),
    ("tonemapping", 1, 1),
    ("ui", 1, 0),
    ("upscaling", 1, 1),
];

/// Two cameras. What both do has two passes, and each effect of the first
/// camera, and the anti-aliasing of the second, has its own.
pub const EFFECTS_3D: &[PassWork<'static>] = &[
    ("SMAA blending weight calculation pass", 1, 1),
    ("SMAA edge detection pass", 1, 1),
    ("SMAA neighborhood blending pass", 1, 1),
    ("auto_exposure", 1, 2),
    ("bin unpacking", 9, 30),
    ("bloom_downsampling_first_pass", 1, 1),
    ("bloom_downsampling_pass", 7, 7),
    ("bloom_upsampling_final_pass", 1, 1),
    ("bloom_upsampling_pass", 7, 7),
    ("clustering Z slicing pass", 2, 2),
    ("clustering allocation global pass", 2, 2),
    ("clustering allocation local pass", 2, 2),
    ("clustering count pass", 2, 2),
    ("clustering populate pass", 2, 2),
    ("contrast_adaptive_sharpening", 1, 1),
    ("depth of field pass (horizontal Gaussian)", 1, 1),
    ("depth of field pass (vertical Gaussian)", 1, 1),
    ("early prepass", 1, 3),
    ("early_mesh_preprocessing", 9, 22),
    ("early_prepass_indirect_parameters_building", 9, 31),
    ("early_view_shadow_indirect_parameters_building", 8, 16),
    ("fxaa", 1, 1),
    ("late_view_shadow_indirect_parameters_building", 8, 16),
    ("main_indirect_parameters_building", 2, 20),
    ("main_opaque_pass_3d", 2, 4),
    ("main_transparent_pass_3d", 2, 2),
    ("motion_blur", 1, 1),
    ("postprocessing", 1, 1),
    ("shadow_directional_light_0_cascade_0", 2, 4),
    ("shadow_directional_light_0_cascade_1", 2, 4),
    ("shadow_directional_light_0_cascade_2", 2, 4),
    ("shadow_directional_light_0_cascade_3", 2, 4),
    ("shadow_point_light_0_+x", 1, 0),
    ("shadow_point_light_0_+y", 1, 0),
    ("shadow_point_light_0_+z", 1, 1),
    ("shadow_point_light_0_-x", 1, 1),
    ("shadow_point_light_0_-y", 1, 2),
    ("shadow_point_light_0_-z", 1, 0),
    ("shadow_spot_light_0", 1, 2),
    ("ssao", 1, 1),
    ("ssao_preprocess_depth", 1, 1),
    ("ssao_spatial_denoise", 1, 1),
    ("taa", 1, 1),
    ("tonemapping", 2, 2),
    ("ui", 2, 0),
    ("uniform allocation", 9, 30),
    ("upscaling", 2, 2),
    ("wireframe_3d", 2, 2),
];

/// The floor and the ball are drawn in the deferred prepass and lit in one
/// draw, so the opaque pass has nothing left. The box is still drawn forward.
pub const DEFERRED_3D: &[PassWork<'static>] = &[
    ("bin unpacking", 8, 17),
    ("clustering Z slicing pass", 1, 1),
    ("clustering allocation global pass", 1, 1),
    ("clustering allocation local pass", 1, 1),
    ("clustering count pass", 1, 1),
    ("clustering populate pass", 1, 1),
    ("copy_deferred_lighting_id", 1, 1),
    ("deferred_lighting", 1, 1),
    ("early deferred prepass", 1, 2),
    ("early prepass", 1, 0),
    ("early_mesh_preprocessing", 8, 12),
    ("early_prepass_indirect_parameters_building", 8, 19),
    ("early_view_shadow_indirect_parameters_building", 4, 8),
    ("late_view_shadow_indirect_parameters_building", 4, 8),
    ("main_indirect_parameters_building", 1, 8),
    ("main_opaque_pass_3d", 1, 0),
    ("main_transparent_pass_3d", 1, 1),
    ("shadow_directional_light_0_cascade_0", 1, 2),
    ("shadow_directional_light_0_cascade_1", 1, 2),
    ("shadow_directional_light_0_cascade_2", 1, 2),
    ("shadow_directional_light_0_cascade_3", 1, 2),
    ("shadow_point_light_0_+x", 1, 0),
    ("shadow_point_light_0_+y", 1, 0),
    ("shadow_point_light_0_+z", 1, 1),
    ("shadow_point_light_0_-x", 1, 1),
    ("shadow_point_light_0_-y", 1, 2),
    ("shadow_point_light_0_-z", 1, 0),
    ("shadow_spot_light_0", 1, 2),
    ("ssr", 1, 1),
    ("tonemapping", 1, 1),
    ("ui", 1, 0),
    ("uniform allocation", 8, 17),
    ("upscaling", 1, 1),
    ("volumetric lighting pass", 1, 1),
    ("wireframe_3d", 1, 1),
];

/// One opaque shape, and three draws that are blended: the sprite, the text
/// and the other shape. Both shapes are drawn once more as lines.
pub const SHAPES_2D: &[PassWork<'static>] = &[
    ("main_opaque_pass_2d", 1, 1),
    ("main_transparent_pass_2d", 1, 3),
    ("tonemapping", 1, 1),
    ("ui", 1, 0),
    ("upscaling", 1, 1),
    ("wireframe_2d", 1, 2),
];

/// The panel with its border, its shadow, the text and the image.
pub const UI: &[PassWork<'static>] = &[
    ("main_opaque_pass_2d", 1, 0),
    ("tonemapping", 1, 1),
    ("ui", 1, 4),
    ("upscaling", 1, 1),
];

//! Tests for what linked libraries agree on.

use ash::vk;
use ash::vk::GraphicsPipelineLibraryFlagsEXT as Parts;
use ash::vk::PipelineCreateFlags2KHR as F;

use super::link_rules::{check_link_flags, check_link_states, LinkState, LinkTarget};
use super::{Multisample, PipelineError};
use crate::shading_rate::FragmentShadingRate;

const VIEWS: &str = "linked shader libraries render the same view mask";
const SUBPASSES: &str = "linked libraries draw in the same subpass, or all outside one";
const SAMPLES: &str = "linked fragment libraries have the same multisample state";
const PATCHES: &str = "linked patch lists and tessellation stages go together";
const RATES: &str = "linked shader libraries have the same shading rate";

const VERTEX_INPUT: usize = 0;
const PRE_RASTER: usize = 1;
const FRAGMENT: usize = 2;
const OUTPUT: usize = 3;

/// One library per part, drawing triangles with a vertex and a fragment
/// shader.
fn quarters() -> [LinkState; 4] {
    let library = |parts, stages| LinkState {
        parts,
        target: LinkTarget::Rendering(0),
        shading_rate: FragmentShadingRate::new(1, 1),
        multisample: Multisample::default(),
        topology: Some(vk::PrimitiveTopology::TRIANGLE_LIST),
        stages,
        colors: 0,
    };
    let none = vk::ShaderStageFlags::empty();
    [
        library(Parts::VERTEX_INPUT_INTERFACE, none),
        library(
            Parts::PRE_RASTERIZATION_SHADERS,
            vk::ShaderStageFlags::VERTEX,
        ),
        library(Parts::FRAGMENT_SHADER, vk::ShaderStageFlags::FRAGMENT),
        library(Parts::FRAGMENT_OUTPUT_INTERFACE, none),
    ]
}

/// What linking the quarters says once `adjust` has changed them.
fn linked(adjust: impl FnOnce(&mut [LinkState; 4])) -> Result<(), PipelineError> {
    let mut libraries = quarters();
    adjust(&mut libraries);
    check_link_states(&libraries)
}

fn refused(reason: &'static str) -> Result<(), PipelineError> {
    Err(PipelineError::Invalid(reason))
}

#[test]
fn shader_libraries_share_a_view_mask() {
    assert_eq!(linked(|_| {}), Ok(()));
    let both_eyes = LinkTarget::Rendering(0b11);
    let one_sided = linked(|all| all[PRE_RASTER].target = both_eyes);
    assert_eq!(one_sided, refused(VIEWS));
    let both = linked(|all| {
        all[PRE_RASTER].target = both_eyes;
        all[FRAGMENT].target = both_eyes;
    });
    assert_eq!(both, Ok(()), "only the shader parts compare view masks");
}

#[test]
fn libraries_draw_in_the_same_subpass() {
    let drawing_in = |parts: &[usize], index| {
        linked(|all| {
            for &part in parts {
                all[part].target = LinkTarget::Subpass(index);
            }
        })
    };
    let drawing = [PRE_RASTER, FRAGMENT, OUTPUT];
    assert_eq!(drawing_in(&drawing, 1), Ok(()));
    let unrelated = drawing_in(&[VERTEX_INPUT], 0);
    assert_eq!(unrelated, Ok(()), "vertex input draws in no subpass");
    for part in drawing {
        let alone = drawing_in(&[part], 0);
        assert_eq!(alone, refused(SUBPASSES), "only part {part} in a pass");
        let elsewhere = linked(|all| {
            for library in all.iter_mut() {
                library.target = LinkTarget::Subpass(0);
            }
            all[part].target = LinkTarget::Subpass(1);
        });
        assert_eq!(elsewhere, refused(SUBPASSES), "part {part} elsewhere");
    }
}

#[test]
fn shader_libraries_share_a_shading_rate() {
    let coarse = FragmentShadingRate::new(2, 2);
    let replaced = FragmentShadingRate {
        combiner_ops: [vk::FragmentShadingRateCombinerOpKHR::REPLACE; 2],
        ..FragmentShadingRate::new(1, 1)
    };
    for rate in [coarse, replaced] {
        for part in [PRE_RASTER, FRAGMENT] {
            let one_sided = linked(|all| all[part].shading_rate = rate);
            assert_eq!(one_sided, refused(RATES), "{rate:?} in part {part}");
        }
        let both = linked(|all| {
            all[PRE_RASTER].shading_rate = rate;
            all[FRAGMENT].shading_rate = rate;
        });
        assert_eq!(both, Ok(()), "only the shader parts compare rates");
    }
}

#[test]
fn fragment_libraries_share_multisample_state() {
    let changes: [fn(&mut Multisample); 5] = [
        |state| state.samples = vk::SampleCountFlags::TYPE_4,
        |state| state.min_sample_shading = Some(0.0),
        |state| state.sample_mask = 1,
        |state| state.alpha_to_coverage = true,
        |state| state.alpha_to_one = true,
    ];
    for change in changes {
        let one_sided = linked(|all| change(&mut all[OUTPUT].multisample));
        assert_eq!(one_sided, refused(SAMPLES));
        let both = linked(|all| {
            change(&mut all[OUTPUT].multisample);
            change(&mut all[FRAGMENT].multisample);
        });
        assert_eq!(both, Ok(()));
        let unrelated = linked(|all| change(&mut all[PRE_RASTER].multisample));
        assert_eq!(unrelated, Ok(()));
    }
}

#[test]
fn sample_masks_compare_the_words_vulkan_reads() {
    let low_word = u64::from(u32::MAX);
    let unread = linked(|all| all[OUTPUT].multisample.sample_mask = low_word);
    assert_eq!(unread, Ok(()));
    let read = linked(|all| {
        all[OUTPUT].multisample.samples = vk::SampleCountFlags::TYPE_64;
        all[FRAGMENT].multisample.samples = vk::SampleCountFlags::TYPE_64;
        all[OUTPUT].multisample.sample_mask = low_word;
    });
    assert_eq!(read, refused(SAMPLES));
}

#[test]
fn a_links_flags_fit_its_libraries() {
    let retained = "link-time optimization needs libraries that retained its info";
    let captured = "linked libraries all capture internal representations, or none does";
    let protected = "a linked pipeline has its libraries' protected access flags";
    let buffered = "a pipeline and its libraries all use descriptor buffers or none do";
    let none = F::empty();
    let optimize = F::LINK_TIME_OPTIMIZATION_EXT;
    let retain = F::RETAIN_LINK_TIME_OPTIMIZATION_INFO_EXT;
    let capture = F::CAPTURE_INTERNAL_REPRESENTATIONS;
    let unprotected = F::NO_PROTECTED_ACCESS_EXT;
    let only = F::PROTECTED_ACCESS_ONLY_EXT;
    let buffers = F::DESCRIPTOR_BUFFER_EXT;
    let cases = [
        (none, [none, none], None),
        (none, [retain, none], None),
        (optimize, [retain, retain], None),
        (optimize, [retain, none], Some(retained)),
        // The link itself may capture or not.
        (none, [capture, capture], None),
        (capture, [none, none], None),
        (capture, [capture, none], Some(captured)),
        (none, [none, capture], Some(captured)),
        (unprotected, [unprotected, unprotected], None),
        (only, [only, only], None),
        (unprotected, [unprotected, none], Some(protected)),
        (none, [unprotected, unprotected], Some(protected)),
        (only, [none, only], Some(protected)),
        (none, [only, only], Some(protected)),
        (unprotected, [only, only], Some(protected)),
        (buffers, [buffers, buffers], None),
        (buffers, [buffers, none], Some(buffered)),
        (buffers, [none, none], Some(buffered)),
        (none, [buffers, buffers], Some(buffered)),
    ];
    for (flags, libraries, refusal) in cases {
        let expected = refusal.map_or(Ok(()), refused);
        let checked = check_link_flags(flags, &libraries);
        assert_eq!(checked, expected, "{flags:?} of {libraries:?}");
    }
}

#[test]
fn patch_lists_link_with_tessellation_stages() {
    let patches = Some(vk::PrimitiveTopology::PATCH_LIST);
    let tessellation = vk::ShaderStageFlags::VERTEX
        | vk::ShaderStageFlags::TESSELLATION_CONTROL
        | vk::ShaderStageFlags::TESSELLATION_EVALUATION;
    let mesh = vk::ShaderStageFlags::MESH_EXT;
    let triangles = Some(vk::PrimitiveTopology::TRIANGLE_LIST);
    let vertex = vk::ShaderStageFlags::VERTEX;
    let cases = [
        (patches, tessellation, Ok(())),
        (triangles, tessellation, refused(PATCHES)),
        (patches, vertex, refused(PATCHES)),
        (None, tessellation, Ok(())),
        (None, vertex, Ok(())),
        (patches, mesh, Ok(())),
    ];
    for (topology, stages, expected) in cases {
        let result = linked(|all| {
            all[VERTEX_INPUT].topology = topology;
            all[PRE_RASTER].stages = stages;
        });
        assert_eq!(result, expected, "{topology:?} with {stages:?}");
    }
}

//! What is known about the passes that use a view's color target: the order
//! in which they run, and the pairs among them that have none.
//!
//! These lists follow upstream. After a merge, the failing test says what
//! differs and prints the order that the scheduler has now.

/// Two passes without an order between them.
pub struct OpenPair {
    /// The short names of the two systems, in alphabetical order.
    pub passes: (&'static str, &'static str),
    /// What can happen, or why nothing can.
    pub meaning: &'static str,
}

/// A system that can read the view target only because it takes the whole world.
pub struct WorldReader {
    /// The system's short name.
    pub name: &'static str,
    /// What it draws to instead.
    pub draws_to: &'static str,
}

/// What is known about the schedule of one kind of camera.
pub struct Known {
    /// The short names of the passes that ask for the color target, in the
    /// order in which they run.
    pub sequence: &'static [&'static str],
    /// The lists of pairs that are open in this schedule.
    pub open_pairs: &'static [&'static [OpenPair]],
    /// Pairs that are open only where a plugin loads that doesn't on the
    /// noop backend. They count only in a schedule that has both passes.
    pub pairs_of_absent_passes: &'static [OpenPair],
    /// The systems that take the whole world and leave the color target alone.
    pub world_readers: &'static [WorldReader],
}

/// The schedule of 3D cameras.
pub const KNOWN_3D: Known = Known {
    sequence: SEQUENCE_3D,
    open_pairs: &[OPEN_IN_2D_AND_3D, OPEN_IN_3D],
    pairs_of_absent_passes: OPEN_WITH_THE_ATMOSPHERE,
    world_readers: WORLD_READERS_IN_3D,
};

/// The schedule of 2D cameras.
pub const KNOWN_2D: Known = Known {
    sequence: SEQUENCE_2D,
    open_pairs: &[OPEN_IN_2D_AND_3D],
    pairs_of_absent_passes: &[],
    world_readers: &[],
};

/// The passes of a 3D camera that ask for its color target, in the order in
/// which they run.
///
/// The scheduler fixes the order of every two of them, except for the open
/// pairs below, which may stand either way round here. A pass that moved is
/// the thing to look at before the list is replaced: a pass that draws after
/// the image went to the camera's target still has an order.
const SEQUENCE_3D: &[&str] = &[
    "msaa_writeback",
    "copy_deferred_lighting_id",
    "deferred_lighting",
    "screen_space_reflections",
    "main_opaque_pass_3d",
    "main_transmissive_pass_3d",
    "main_transparent_pass_3d",
    "oit_resolve",
    "volumetric_fog",
    "wireframe_3d",
    "temporal_anti_alias",
    "motion_blur",
    "bloom",
    "depth_of_field",
    "post_processing",
    "auto_exposure",
    "tonemapping",
    "blur_regions_pass<32>",
    "smaa",
    "fxaa",
    "cas",
    "ui_pass",
    "upscaling",
];

/// The same for a 2D camera.
const SEQUENCE_2D: &[&str] = &[
    "msaa_writeback",
    "main_opaque_pass_2d",
    "main_transparent_pass_2d",
    "wireframe_2d",
    "bloom",
    "post_processing",
    "tonemapping",
    "fxaa",
    "smaa",
    "blur_regions_pass<32>",
    "cas",
    "ui_pass",
    "upscaling",
];

const BLUR_AFTER_ANTI_ALIASING: &str = "Both run after tonemapping, in the same set, and name \
    nothing else. If a camera has both, the backdrop blur of UI nodes and this pass can each \
    read the image before the other has written it.";

/// Open in the schedules of 2D and of 3D cameras.
const OPEN_IN_2D_AND_3D: &[OpenPair] = &[
    OpenPair {
        passes: ("blur_regions_pass<32>", "cas"),
        meaning: BLUR_AFTER_ANTI_ALIASING,
    },
    OpenPair {
        passes: ("blur_regions_pass<32>", "fxaa"),
        meaning: BLUR_AFTER_ANTI_ALIASING,
    },
    OpenPair {
        passes: ("blur_regions_pass<32>", "smaa"),
        meaning: BLUR_AFTER_ANTI_ALIASING,
    },
    OpenPair {
        passes: ("fxaa", "smaa"),
        meaning: "Both only say that they run after tonemapping. A camera with both kinds of \
            anti-aliasing is unusual, but nothing forbids it.",
    },
];

const EXPOSURE_AMONG_EFFECTS: &str = "Auto exposure measures how bright the image is and \
    writes nothing to it. It only says that it runs before tonemapping. So whether it measures \
    the image before or after this effect has changed it is the scheduler's choice, and the \
    exposure differs with it.";

/// Open in the schedule of 3D cameras only.
const OPEN_IN_3D: &[OpenPair] = &[
    OpenPair {
        passes: ("auto_exposure", "bloom"),
        meaning: EXPOSURE_AMONG_EFFECTS,
    },
    OpenPair {
        passes: ("auto_exposure", "depth_of_field"),
        meaning: EXPOSURE_AMONG_EFFECTS,
    },
    OpenPair {
        passes: ("auto_exposure", "motion_blur"),
        meaning: EXPOSURE_AMONG_EFFECTS,
    },
    OpenPair {
        passes: ("auto_exposure", "post_processing"),
        meaning: EXPOSURE_AMONG_EFFECTS,
    },
    OpenPair {
        passes: ("copy_deferred_lighting_id", "msaa_writeback"),
        meaning: "Harmless. The first asks for the view target only so that it runs for views \
            that have one. It copies from the deferred prepass to a depth texture of its own.",
    },
    OpenPair {
        passes: ("volumetric_fog", "wireframe_3d"),
        meaning: "Both run between the main passes and the first effects, and name nothing \
            else. The lines of a wireframe are covered by the fog or drawn over it, as the \
            scheduler chooses.",
    },
];

/// Open in the schedule of 3D cameras wherever the atmosphere plugin loads.
/// On the noop backend it never does (see `DeviceProfile`), so this test
/// can't see the pair: `software_device.rs` checks it on a real device. Here
/// it is listed to be known, and counts as known only in a schedule that has
/// both passes. Such a schedule fails the test all the same, since the
/// recorded order has no `render_sky`: then record it.
const OPEN_WITH_THE_ATMOSPHERE: &[OpenPair] = &[OpenPair {
    passes: ("main_transmissive_pass_3d", "render_sky"),
    meaning: "Both run between the opaque and the transparent pass. A transmissive mesh \
        shows a copy of what was drawn before it, so whether the sky is in that copy depends \
        on which of the two the scheduler runs first.",
}];

/// The systems of the 3D schedule that draw mesh phases, for which they take the world.
const WORLD_READERS_IN_3D: &[WorldReader] = &[
    WorldReader {
        name: "early_deferred_prepass",
        draws_to: "the deferred prepass textures",
    },
    WorldReader {
        name: "early_prepass",
        draws_to: "the prepass textures",
    },
    WorldReader {
        name: "late_deferred_prepass",
        draws_to: "the deferred prepass textures",
    },
    WorldReader {
        name: "late_prepass",
        draws_to: "the prepass textures",
    },
    WorldReader {
        name: "per_view_shadow_pass<false>",
        draws_to: "a shadow map",
    },
    WorldReader {
        name: "per_view_shadow_pass<true>",
        draws_to: "a shadow map",
    },
    WorldReader {
        name: "shared_shadow_pass<false>",
        draws_to: "a shadow map",
    },
    WorldReader {
        name: "shared_shadow_pass<true>",
        draws_to: "a shadow map",
    },
];

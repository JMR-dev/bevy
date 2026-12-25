//! The def names that only one side has in Bevy today, each read against the
//! shader it is for.
//!
//! What Rust sets and no shader reads is harmless today: the shader takes that
//! case in an `@else`, or has nothing that depends on it. What a shader reads
//! and Rust never sets is a switch that is always off. They are listed so that
//! the next one stands out. When upstream removes or pairs one, the test fails
//! until its line is taken out here.

use crate::audit::{Built, Known, OneSided};

pub const KNOWN: Known = Known {
    // FXAA's two thresholds, each with the names of `Sensitivity::get_str`.
    built: &[Built {
        patterns: &["EDGE_THRESH_{}", "EDGE_THRESH_MIN_{}"],
        parts: &["LOW", "MEDIUM", "HIGH", "ULTRA", "EXTREME"],
    }],
    set_never_read: SET_NEVER_READ,
    read_never_set: READ_NEVER_SET,
};

const SET_NEVER_READ: &[OneSided] = &[
    OneSided {
        name: "AVAILABLE_STORAGE_BUFFER_BINDINGS",
        why: "The built-in shaders read the two comparisons that the pipeline cache derives \
            from this number, `..__GE_3` and `..__GE_6`, and never the number.",
    },
    OneSided {
        name: "BLEND_ALPHA",
        why: "The prepass sets it for alpha blending. Its shaders ask only for \
            `BLEND_PREMULTIPLIED_ALPHA`.",
    },
    OneSided {
        name: "COUNT_PASS",
        why: "The opposite of `POPULATE_PASS`, which the cluster shader reads with an `@else`.",
    },
    OneSided {
        name: "DEFERRED_LIGHTING_PIPELINE",
        why: "Marks the deferred lighting pipeline. No shader asks which pipeline it is in.",
    },
    OneSided {
        name: "IN_LINEAR_RGB",
        why: "The gradient shader takes linear RGB when no other `IN_` def is set.",
    },
    OneSided {
        name: "MAIN_PHASE",
        why: "The third case beside `EARLY_PHASE` and `LATE_PHASE`, which the shader that \
            builds indirect parameters reads with an `@else`.",
    },
    OneSided {
        name: "MESHLET_SECOND_CULLING_PASS",
        why: "The opposite of `MESHLET_FIRST_CULLING_PASS`, which the meshlet shaders negate.",
    },
    OneSided {
        name: "MESH_PIPELINE",
        why: "Marks the main mesh pipeline. Shaders ask for `PREPASS_PIPELINE` and take \
            this one otherwise.",
    },
    OneSided {
        name: "MOTION_VECTOR_PREPASS_OR_DEFERRED_PREPASS",
        why: "Set beside `NORMAL_PREPASS_OR_DEFERRED_PREPASS`, which is read. No shader \
            asks for this combination.",
    },
    OneSided {
        name: "VERBOSE_SHADER_ERROR",
        why: "Not a def: an environment variable that the pipeline cache reads.",
    },
    OneSided {
        name: "VIEW_PROJECTION_NONSTANDARD",
        why: "The third case beside `VIEW_PROJECTION_PERSPECTIVE` and \
            `VIEW_PROJECTION_ORTHOGRAPHIC`, which the shaders read with an `@else`.",
    },
];

const READ_NEVER_SET: &[OneSided] = &[
    OneSided {
        name: "CLUSTERED_FORWARD_DEBUG_CLUSTER_COHERENCY",
        why: "A debug view of light clusters. Nothing in the repository can switch it on.",
    },
    OneSided {
        name: "CLUSTERED_FORWARD_DEBUG_CLUSTER_COMPLEXITY",
        why: "A debug view of light clusters. Nothing in the repository can switch it on.",
    },
    OneSided {
        name: "CLUSTERED_FORWARD_DEBUG_Z_SLICES",
        why: "A debug view of light clusters. Nothing in the repository can switch it on.",
    },
    OneSided {
        name: "DIRECTIONAL_LIGHT_SHADOW_MAP_DEBUG_CASCADES",
        why: "A debug view of shadow cascades. Nothing in the repository can switch it on.",
    },
    OneSided {
        name: "NO_DIRECTIONAL_LIGHT_SOFT_SHADOWS",
        why: "A switch in Solari's light sampling that nothing sets, so shadows are always soft.",
    },
    OneSided {
        name: "NO_JITTER_WORLD_CACHE",
        why: "A switch in Solari's world cache that nothing sets, so queries always jitter.",
    },
    OneSided {
        name: "SRGB_CONVERSION",
        why: "The mip generation shader would convert its result to sRGB. The pipeline \
            that uses it never asks for that.",
    },
    OneSided {
        name: "VISUALIZE_WORLD_CACHE",
        why: "A debug view of Solari's world cache. Nothing in the repository can switch it on.",
    },
];

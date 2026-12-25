//! The commands the crate doesn't call, and why.
//!
//! Extensions for platforms this backend doesn't target aren't listed: the
//! registry says which those are. "Here" means NVIDIA 620.85.02 and
//! llvmpipe (Mesa 26.3.2), the drivers the crate is developed against.

use core::ffi::CStr;

/// Why none of an extension's commands are called.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ExtensionReason {
    /// The crate uses this newer extension or core feature instead.
    Superseded(&'static str),
    /// No driver here offers it, so support couldn't be tested.
    NotOffered,
    /// The drivers here offer only a later, incompatible revision than the
    /// one ash 0.38 binds.
    OtherRevision,
    /// `ash-window` calls it.
    AshWindow,
    /// The validation layer that offers it crashes in it.
    LayerCrash,
    /// Not wrapped yet, for this reason.
    Deferred(&'static str),
}

/// Why one command isn't called though its version or extension is
/// otherwise covered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CommandReason {
    /// The crate calls this command, which does the same or more.
    Uses(&'static str),
    /// It needs this feature or memory type, which no driver here offers.
    NotOffered(&'static str),
    /// ash calls it while loading.
    AshLoads,
    /// It records addresses or descriptors so a capture tool can replay
    /// them.
    CaptureReplay,
    /// Not wrapped yet, for this reason.
    Deferred(&'static str),
}

use CommandReason::{AshLoads, CaptureReplay, NotOffered, Uses};

pub(super) const EXTENSIONS: &[(&CStr, ExtensionReason)] = {
    use ExtensionReason as R;
    &[
        (ash::amd::display_native_hdr::NAME, R::NotOffered),
        (ash::amd::shader_info::NAME, R::NotOffered),
        (ash::amdx::shader_enqueue::NAME, R::OtherRevision),
        (
            ash::ext::buffer_device_address::NAME,
            R::Superseded("core 1.2 buffer device addresses"),
        ),
        (
            ash::ext::debug_marker::NAME,
            R::Superseded("VK_EXT_debug_utils"),
        ),
        (
            ash::ext::debug_report::NAME,
            R::Superseded("VK_EXT_debug_utils"),
        ),
        (ash::ext::image_compression_control::NAME, R::NotOffered),
        (ash::ext::pipeline_properties::NAME, R::NotOffered),
        (ash::ext::validation_cache::NAME, R::LayerCrash),
        (ash::google::display_timing::NAME, R::NotOffered),
        (ash::huawei::cluster_culling_shader::NAME, R::NotOffered),
        (ash::huawei::invocation_mask::NAME, R::NotOffered),
        (ash::huawei::subpass_shading::NAME, R::NotOffered),
        (ash::intel::performance_query::NAME, R::NotOffered),
        (ash::khr::display_swapchain::NAME, R::NotOffered),
        (ash::khr::performance_query::NAME, R::NotOffered),
        (
            ash::khr::shared_presentable_image::NAME,
            R::Deferred("one image stays acquired across presents, which needs its own swapchain flow and a window to test in"),
        ),
        (ash::khr::wayland_surface::NAME, R::AshWindow),
        (ash::khr::xcb_surface::NAME, R::AshWindow),
        (ash::khr::xlib_surface::NAME, R::AshWindow),
        (
            ash::nv::external_memory_capabilities::NAME,
            R::Superseded("core 1.1 external memory capabilities"),
        ),
        (ash::nv::external_memory_rdma::NAME, R::NotOffered),
        (
            ash::nv::mesh_shader::NAME,
            R::Superseded("VK_EXT_mesh_shader"),
        ),
        (
            ash::nv::ray_tracing::NAME,
            R::Superseded("VK_KHR_ray_tracing_pipeline"),
        ),
        (ash::qcom::tile_properties::NAME, R::NotOffered),
        (ash::valve::descriptor_set_host_mapping::NAME, R::NotOffered),
    ]
};

/// Commands by their core name when core has them, else by their own.
pub(super) const COMMANDS: &[(&str, CommandReason)] = &[
    // Core 1.0 commands with an extensible form.
    ("bind_buffer_memory", Uses("bind_buffer_memory2")),
    ("bind_image_memory", Uses("bind_image_memory2")),
    ("cmd_begin_render_pass", Uses("cmd_begin_render_pass2")),
    ("cmd_blit_image", Uses("cmd_blit_image2")),
    ("cmd_copy_image", Uses("cmd_copy_image2")),
    ("cmd_end_render_pass", Uses("cmd_end_render_pass2")),
    ("cmd_next_subpass", Uses("cmd_next_subpass2")),
    ("cmd_pipeline_barrier", Uses("cmd_pipeline_barrier2")),
    ("cmd_reset_event", Uses("cmd_reset_event2")),
    ("cmd_resolve_image", Uses("cmd_resolve_image2")),
    ("cmd_set_event", Uses("cmd_set_event2")),
    ("cmd_wait_events", Uses("cmd_wait_events2")),
    ("cmd_write_timestamp", Uses("cmd_write_timestamp2")),
    ("create_render_pass", Uses("create_render_pass2")),
    (
        "get_image_sparse_memory_requirements",
        Uses("get_image_sparse_memory_requirements2"),
    ),
    (
        "get_physical_device_features",
        Uses("get_physical_device_features2"),
    ),
    (
        "get_physical_device_format_properties",
        Uses("get_physical_device_format_properties2"),
    ),
    (
        "get_physical_device_image_format_properties",
        Uses("get_physical_device_image_format_properties2"),
    ),
    (
        "get_physical_device_sparse_image_format_properties",
        Uses("get_physical_device_sparse_image_format_properties2"),
    ),
    (
        "get_render_area_granularity",
        Uses("get_rendering_area_granularity"),
    ),
    ("queue_submit", Uses("queue_submit2")),
    // Extensible forms that add nothing the crate needs.
    ("acquire_next_image2_khr", Uses("acquire_next_image")),
    (
        "cmd_bind_descriptor_buffer_embedded_samplers2_ext",
        Uses("cmd_bind_descriptor_buffer_embedded_samplers"),
    ),
    ("cmd_copy_buffer2", Uses("cmd_copy_buffer")),
    (
        "cmd_copy_buffer_to_image2",
        Uses("cmd_copy_buffer_to_image"),
    ),
    (
        "cmd_copy_image_to_buffer2",
        Uses("cmd_copy_image_to_buffer"),
    ),
    ("cmd_push_constants2_khr", Uses("cmd_push_constants")),
    (
        "cmd_push_descriptor_set2_khr",
        Uses("cmd_push_descriptor_set"),
    ),
    (
        "cmd_push_descriptor_set_with_template2_khr",
        Uses("cmd_push_descriptor_set_with_template"),
    ),
    (
        "cmd_set_descriptor_buffer_offsets2_ext",
        Uses("cmd_set_descriptor_buffer_offsets"),
    ),
    (
        "cmd_write_buffer_marker2_amd",
        Uses("cmd_write_buffer_marker"),
    ),
    ("get_device_queue2", NotOffered("protectedMemory")),
    (
        "get_physical_device_surface_formats2_khr",
        Uses("get_physical_device_surface_formats"),
    ),
    (
        "get_queue_checkpoint_data2_nv",
        Uses("get_queue_checkpoint_data"),
    ),
    // Work the crate does another way.
    ("free_command_buffers", Uses("reset_command_pool")),
    ("queue_wait_idle", Uses("wait_semaphores")),
    ("reset_command_buffer", Uses("reset_command_pool")),
    ("reset_descriptor_pool", Uses("free_descriptor_sets")),
    // Loading, and layers on devices, which Vulkan no longer has.
    (
        "enumerate_device_layer_properties",
        Uses("enumerate_instance_layer_properties"),
    ),
    ("enumerate_instance_version", AshLoads),
    ("get_device_proc_addr", AshLoads),
    ("get_instance_proc_addr", AshLoads),
    // Optional features.
    (
        "build_acceleration_structures_khr",
        NotOffered("accelerationStructureHostCommands"),
    ),
    ("build_micromaps_ext", NotOffered("micromapHostCommands")),
    (
        "cmd_build_acceleration_structures_indirect_khr",
        NotOffered("accelerationStructureIndirectBuild"),
    ),
    (
        "copy_acceleration_structure_khr",
        NotOffered("accelerationStructureHostCommands"),
    ),
    (
        "copy_acceleration_structure_to_memory_khr",
        NotOffered("accelerationStructureHostCommands"),
    ),
    (
        "copy_memory_to_acceleration_structure_khr",
        NotOffered("accelerationStructureHostCommands"),
    ),
    (
        "copy_memory_to_micromap_ext",
        NotOffered("micromapHostCommands"),
    ),
    ("copy_micromap_ext", NotOffered("micromapHostCommands")),
    (
        "copy_micromap_to_memory_ext",
        NotOffered("micromapHostCommands"),
    ),
    (
        "get_device_group_peer_memory_features",
        NotOffered("a device group of two or more devices"),
    ),
    (
        "get_device_memory_commitment",
        NotOffered("a LAZILY_ALLOCATED memory type"),
    ),
    (
        "write_acceleration_structures_properties_khr",
        NotOffered("accelerationStructureHostCommands"),
    ),
    (
        "write_micromaps_properties_ext",
        NotOffered("micromapHostCommands"),
    ),
    // Capture and replay.
    (
        "get_acceleration_structure_opaque_capture_descriptor_data_ext",
        CaptureReplay,
    ),
    ("get_buffer_opaque_capture_address", CaptureReplay),
    (
        "get_buffer_opaque_capture_descriptor_data_ext",
        CaptureReplay,
    ),
    ("get_device_memory_opaque_capture_address", CaptureReplay),
    (
        "get_image_opaque_capture_descriptor_data_ext",
        CaptureReplay,
    ),
    (
        "get_image_view_opaque_capture_descriptor_data_ext",
        CaptureReplay,
    ),
    (
        "get_sampler_opaque_capture_descriptor_data_ext",
        CaptureReplay,
    ),
    // Still to come.
    (
        "get_device_image_sparse_memory_requirements",
        CommandReason::Deferred("sparse images ask once they exist"),
    ),
    (
        "get_device_image_subresource_layout_khr",
        CommandReason::Deferred("images are never linear"),
    ),
    (
        "get_image_subresource_layout2_ext",
        CommandReason::Deferred("host copies pack texels and never read raw layouts"),
    ),
    (
        "get_image_subresource_layout2_khr",
        CommandReason::Deferred("host copies pack texels and never read raw layouts"),
    ),
    (
        "get_physical_device_video_encode_quality_level_properties_khr",
        CommandReason::Deferred("quality levels are set without the driver's suggestions"),
    ),
    (
        "get_swapchain_counter_ext",
        CommandReason::Deferred("needs a swapchain on a display taken from the desktop"),
    ),
    (
        "set_debug_utils_object_tag_ext",
        CommandReason::Deferred("objects have names but no binary tags"),
    ),
    (
        "submit_debug_utils_message_ext",
        CommandReason::Deferred("the crate logs through tracing"),
    ),
    (
        "update_video_session_parameters_khr",
        CommandReason::Deferred("parameter sets are fixed when parameters are made"),
    ),
];

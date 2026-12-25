//! The features this crate asks a device for. The compiler checks each
//! name against the generated tables.

use crate::capabilities::capability::Feature;

impl Feature {
    pub(crate) const ACCELERATION_STRUCTURE: Self = Self::new("accelerationStructure");
    pub(crate) const ATTACHMENT_FEEDBACK_LOOP_LAYOUT: Self =
        Self::new("attachmentFeedbackLoopLayout");
    pub(crate) const ATTACHMENT_FRAGMENT_SHADING_RATE: Self =
        Self::new("attachmentFragmentShadingRate");
    pub(crate) const CONDITIONAL_RENDERING: Self = Self::new("conditionalRendering");
    pub(crate) const CUBIC_RANGE_CLAMP: Self = Self::new("cubicRangeClamp");
    pub(crate) const DESCRIPTOR_BINDING_STORAGE_BUFFER_UPDATE_AFTER_BIND: Self =
        Self::new("descriptorBindingStorageBufferUpdateAfterBind");
    pub(crate) const DESCRIPTOR_BINDING_STORAGE_TEXEL_BUFFER_UPDATE_AFTER_BIND: Self =
        Self::new("descriptorBindingStorageTexelBufferUpdateAfterBind");
    pub(crate) const DESCRIPTOR_BINDING_UNIFORM_BUFFER_UPDATE_AFTER_BIND: Self =
        Self::new("descriptorBindingUniformBufferUpdateAfterBind");
    pub(crate) const DESCRIPTOR_BINDING_UNIFORM_TEXEL_BUFFER_UPDATE_AFTER_BIND: Self =
        Self::new("descriptorBindingUniformTexelBufferUpdateAfterBind");
    pub(crate) const DESCRIPTOR_BUFFER: Self = Self::new("descriptorBuffer");
    pub(crate) const DEVICE_GENERATED_COMMANDS: Self = Self::new("deviceGeneratedCommands");
    pub(crate) const DEVICE_GENERATED_COMPUTE: Self = Self::new("deviceGeneratedCompute");
    pub(crate) const DEVICE_GENERATED_COMPUTE_PIPELINES: Self =
        Self::new("deviceGeneratedComputePipelines");
    pub(crate) const DYNAMIC_RENDERING_LOCAL_READ: Self = Self::new("dynamicRenderingLocalRead");
    pub(crate) const EXCLUSIVE_SCISSOR: Self = Self::new("exclusiveScissor");
    pub(crate) const EXTENDED_SPARSE_ADDRESS_SPACE: Self = Self::new("extendedSparseAddressSpace");
    pub(crate) const FORMAT_RGBA10X6_WITHOUT_Y_CB_CR_SAMPLER: Self =
        Self::new("formatRgba10x6WithoutYCbCrSampler");
    pub(crate) const FRAGMENT_DENSITY_MAP: Self = Self::new("fragmentDensityMap");
    pub(crate) const GEOMETRY_SHADER: Self = Self::new("geometryShader");
    pub(crate) const GRAPHICS_PIPELINE_LIBRARY: Self = Self::new("graphicsPipelineLibrary");
    pub(crate) const IMAGE2_D_VIEW_OF3_D: Self = Self::new("image2DViewOf3D");
    pub(crate) const IMAGE_CUBE_ARRAY: Self = Self::new("imageCubeArray");
    pub(crate) const INDEX_TYPE_UINT8: Self = Self::new("indexTypeUint8");
    pub(crate) const INVOCATION_MASK: Self = Self::new("invocationMask");
    pub(crate) const MAINTENANCE5: Self = Self::new("maintenance5");
    pub(crate) const MAINTENANCE6: Self = Self::new("maintenance6");
    pub(crate) const MESH_SHADER: Self = Self::new("meshShader");
    pub(crate) const MICROMAP: Self = Self::new("micromap");
    pub(crate) const MULTISAMPLED_RENDER_TO_SINGLE_SAMPLED: Self =
        Self::new("multisampledRenderToSingleSampled");
    pub(crate) const MULTIVIEW: Self = Self::new("multiview");
    pub(crate) const MULTIVIEW_GEOMETRY_SHADER: Self = Self::new("multiviewGeometryShader");
    pub(crate) const MULTIVIEW_MESH_SHADER: Self = Self::new("multiviewMeshShader");
    pub(crate) const MULTIVIEW_TESSELLATION_SHADER: Self = Self::new("multiviewTessellationShader");
    pub(crate) const NESTED_COMMAND_BUFFER: Self = Self::new("nestedCommandBuffer");
    pub(crate) const OPTICAL_FLOW: Self = Self::new("opticalFlow");
    pub(crate) const PAGEABLE_DEVICE_LOCAL_MEMORY: Self = Self::new("pageableDeviceLocalMemory");
    pub(crate) const PIPELINE_EXECUTABLE_INFO: Self = Self::new("pipelineExecutableInfo");
    pub(crate) const PIPELINE_FRAGMENT_SHADING_RATE: Self =
        Self::new("pipelineFragmentShadingRate");
    pub(crate) const PIPELINE_LIBRARY_GROUP_HANDLES: Self =
        Self::new("pipelineLibraryGroupHandles");
    pub(crate) const PRESENT_ID: Self = Self::new("presentId");
    pub(crate) const PRESENT_WAIT: Self = Self::new("presentWait");
    pub(crate) const PRIMITIVE_FRAGMENT_SHADING_RATE: Self =
        Self::new("primitiveFragmentShadingRate");
    pub(crate) const PRIMITIVE_FRAGMENT_SHADING_RATE_MESH_SHADER: Self =
        Self::new("primitiveFragmentShadingRateMeshShader");
    pub(crate) const PRIMITIVE_TOPOLOGY_LIST_RESTART: Self =
        Self::new("primitiveTopologyListRestart");
    pub(crate) const PRIMITIVE_TOPOLOGY_PATCH_LIST_RESTART: Self =
        Self::new("primitiveTopologyPatchListRestart");
    pub(crate) const RAY_QUERY: Self = Self::new("rayQuery");
    pub(crate) const RAY_TRACING_MAINTENANCE1: Self = Self::new("rayTracingMaintenance1");
    pub(crate) const RAY_TRACING_PIPELINE: Self = Self::new("rayTracingPipeline");
    pub(crate) const RAY_TRACING_PIPELINE_SHADER_GROUP_HANDLE_CAPTURE_REPLAY: Self =
        Self::new("rayTracingPipelineShaderGroupHandleCaptureReplay");
    pub(crate) const RAY_TRACING_PIPELINE_SHADER_GROUP_HANDLE_CAPTURE_REPLAY_MIXED: Self =
        Self::new("rayTracingPipelineShaderGroupHandleCaptureReplayMixed");
    pub(crate) const ROBUST_BUFFER_ACCESS: Self = Self::new("robustBufferAccess");
    pub(crate) const ROBUST_BUFFER_ACCESS2: Self = Self::new("robustBufferAccess2");
    pub(crate) const SAMPLER2_D_VIEW_OF3_D: Self = Self::new("sampler2DViewOf3D");
    pub(crate) const SAMPLER_MIRROR_CLAMP_TO_EDGE: Self = Self::new("samplerMirrorClampToEdge");
    pub(crate) const SEPARATE_DEPTH_STENCIL_LAYOUTS: Self =
        Self::new("separateDepthStencilLayouts");
    pub(crate) const SHADER_IMAGE_FLOAT32_ATOMICS: Self = Self::new("shaderImageFloat32Atomics");
    pub(crate) const SHADER_IMAGE_FLOAT32_ATOMIC_ADD: Self =
        Self::new("shaderImageFloat32AtomicAdd");
    pub(crate) const SHADER_IMAGE_FLOAT32_ATOMIC_MIN_MAX: Self =
        Self::new("shaderImageFloat32AtomicMinMax");
    pub(crate) const SHADER_IMAGE_INT64_ATOMICS: Self = Self::new("shaderImageInt64Atomics");
    pub(crate) const SHADER_MODULE_IDENTIFIER: Self = Self::new("shaderModuleIdentifier");
    pub(crate) const SHADER_TILE_IMAGE_COLOR_READ_ACCESS: Self =
        Self::new("shaderTileImageColorReadAccess");
    pub(crate) const SHADER_TILE_IMAGE_DEPTH_READ_ACCESS: Self =
        Self::new("shaderTileImageDepthReadAccess");
    pub(crate) const SHADER_TILE_IMAGE_STENCIL_READ_ACCESS: Self =
        Self::new("shaderTileImageStencilReadAccess");
    pub(crate) const SHADING_RATE_IMAGE: Self = Self::new("shadingRateImage");
    pub(crate) const SPARSE_IMAGE_FLOAT32_ATOMICS: Self = Self::new("sparseImageFloat32Atomics");
    pub(crate) const SPARSE_IMAGE_FLOAT32_ATOMIC_ADD: Self =
        Self::new("sparseImageFloat32AtomicAdd");
    pub(crate) const SPARSE_IMAGE_FLOAT32_ATOMIC_MIN_MAX: Self =
        Self::new("sparseImageFloat32AtomicMinMax");
    pub(crate) const SPARSE_IMAGE_INT64_ATOMICS: Self = Self::new("sparseImageInt64Atomics");
    pub(crate) const SUBPASS_SHADING: Self = Self::new("subpassShading");
    pub(crate) const TASK_SHADER: Self = Self::new("taskShader");
    pub(crate) const TESSELLATION_SHADER: Self = Self::new("tessellationShader");
    pub(crate) const TRANSFORM_FEEDBACK: Self = Self::new("transformFeedback");
    pub(crate) const VARIABLE_POINTERS: Self = Self::new("variablePointers");
    pub(crate) const VARIABLE_POINTERS_STORAGE_BUFFER: Self =
        Self::new("variablePointersStorageBuffer");
}

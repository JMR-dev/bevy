//! The features this crate asks a device for. A name the generated tables
//! lack stops the build: see [`Feature::new`].

use crate::capabilities::capability::Feature;

impl Feature {
    pub(crate) const ACCELERATION_STRUCTURE: Self = Self::new("accelerationStructure");
    pub(crate) const ALPHA_TO_ONE: Self = Self::new("alphaToOne");
    pub(crate) const ATTACHMENT_FEEDBACK_LOOP_DYNAMIC_STATE: Self =
        Self::new("attachmentFeedbackLoopDynamicState");
    pub(crate) const ATTACHMENT_FEEDBACK_LOOP_LAYOUT: Self =
        Self::new("attachmentFeedbackLoopLayout");
    pub(crate) const ATTACHMENT_FRAGMENT_SHADING_RATE: Self =
        Self::new("attachmentFragmentShadingRate");
    pub(crate) const BRESENHAM_LINES: Self = Self::new("bresenhamLines");
    pub(crate) const COLOR_WRITE_ENABLE: Self = Self::new("colorWriteEnable");
    pub(crate) const COMPUTE_FULL_SUBGROUPS: Self = Self::new("computeFullSubgroups");
    pub(crate) const CONDITIONAL_RENDERING: Self = Self::new("conditionalRendering");
    pub(crate) const CORNER_SAMPLED_IMAGE: Self = Self::new("cornerSampledImage");
    pub(crate) const COVERAGE_REDUCTION_MODE: Self = Self::new("coverageReductionMode");
    pub(crate) const CUBIC_RANGE_CLAMP: Self = Self::new("cubicRangeClamp");
    pub(crate) const DEPTH_BIAS_CLAMP: Self = Self::new("depthBiasClamp");
    pub(crate) const DEPTH_BIAS_CONTROL: Self = Self::new("depthBiasControl");
    pub(crate) const DEPTH_BIAS_EXACT: Self = Self::new("depthBiasExact");
    pub(crate) const DEPTH_BOUNDS: Self = Self::new("depthBounds");
    pub(crate) const DEPTH_CLAMP: Self = Self::new("depthClamp");
    pub(crate) const DEPTH_CLIP_CONTROL: Self = Self::new("depthClipControl");
    pub(crate) const DEPTH_CLIP_ENABLE: Self = Self::new("depthClipEnable");
    pub(crate) const DESCRIPTOR_BINDING_STORAGE_BUFFER_UPDATE_AFTER_BIND: Self =
        Self::new("descriptorBindingStorageBufferUpdateAfterBind");
    pub(crate) const DESCRIPTOR_BINDING_STORAGE_TEXEL_BUFFER_UPDATE_AFTER_BIND: Self =
        Self::new("descriptorBindingStorageTexelBufferUpdateAfterBind");
    pub(crate) const DESCRIPTOR_BINDING_UNIFORM_BUFFER_UPDATE_AFTER_BIND: Self =
        Self::new("descriptorBindingUniformBufferUpdateAfterBind");
    pub(crate) const DESCRIPTOR_BINDING_UNIFORM_TEXEL_BUFFER_UPDATE_AFTER_BIND: Self =
        Self::new("descriptorBindingUniformTexelBufferUpdateAfterBind");
    pub(crate) const DESCRIPTOR_BUFFER: Self = Self::new("descriptorBuffer");
    pub(crate) const DESCRIPTOR_BUFFER_CAPTURE_REPLAY: Self =
        Self::new("descriptorBufferCaptureReplay");
    pub(crate) const DEVICE_GENERATED_COMMANDS: Self = Self::new("deviceGeneratedCommands");
    pub(crate) const DEVICE_GENERATED_COMPUTE: Self = Self::new("deviceGeneratedCompute");
    pub(crate) const DEVICE_GENERATED_COMPUTE_PIPELINES: Self =
        Self::new("deviceGeneratedComputePipelines");
    pub(crate) const DISPLACEMENT_MICROMAP: Self = Self::new("displacementMicromap");
    pub(crate) const DRAW_INDIRECT_COUNT: Self = Self::new("drawIndirectCount");
    pub(crate) const DUAL_SRC_BLEND: Self = Self::new("dualSrcBlend");
    pub(crate) const DYNAMIC_RENDERING_LOCAL_READ: Self = Self::new("dynamicRenderingLocalRead");
    pub(crate) const EXCLUSIVE_SCISSOR: Self = Self::new("exclusiveScissor");
    pub(crate) const EXTENDED_DYNAMIC_STATE2_LOGIC_OP: Self =
        Self::new("extendedDynamicState2LogicOp");
    pub(crate) const EXTENDED_DYNAMIC_STATE2_PATCH_CONTROL_POINTS: Self =
        Self::new("extendedDynamicState2PatchControlPoints");
    pub(crate) const EXTENDED_DYNAMIC_STATE3_ALPHA_TO_COVERAGE_ENABLE: Self =
        Self::new("extendedDynamicState3AlphaToCoverageEnable");
    pub(crate) const EXTENDED_DYNAMIC_STATE3_ALPHA_TO_ONE_ENABLE: Self =
        Self::new("extendedDynamicState3AlphaToOneEnable");
    pub(crate) const EXTENDED_DYNAMIC_STATE3_COLOR_BLEND_ADVANCED: Self =
        Self::new("extendedDynamicState3ColorBlendAdvanced");
    pub(crate) const EXTENDED_DYNAMIC_STATE3_COLOR_BLEND_ENABLE: Self =
        Self::new("extendedDynamicState3ColorBlendEnable");
    pub(crate) const EXTENDED_DYNAMIC_STATE3_COLOR_BLEND_EQUATION: Self =
        Self::new("extendedDynamicState3ColorBlendEquation");
    pub(crate) const EXTENDED_DYNAMIC_STATE3_COLOR_WRITE_MASK: Self =
        Self::new("extendedDynamicState3ColorWriteMask");
    pub(crate) const EXTENDED_DYNAMIC_STATE3_CONSERVATIVE_RASTERIZATION_MODE: Self =
        Self::new("extendedDynamicState3ConservativeRasterizationMode");
    pub(crate) const EXTENDED_DYNAMIC_STATE3_COVERAGE_MODULATION_MODE: Self =
        Self::new("extendedDynamicState3CoverageModulationMode");
    pub(crate) const EXTENDED_DYNAMIC_STATE3_COVERAGE_MODULATION_TABLE: Self =
        Self::new("extendedDynamicState3CoverageModulationTable");
    pub(crate) const EXTENDED_DYNAMIC_STATE3_COVERAGE_MODULATION_TABLE_ENABLE: Self =
        Self::new("extendedDynamicState3CoverageModulationTableEnable");
    pub(crate) const EXTENDED_DYNAMIC_STATE3_COVERAGE_REDUCTION_MODE: Self =
        Self::new("extendedDynamicState3CoverageReductionMode");
    pub(crate) const EXTENDED_DYNAMIC_STATE3_COVERAGE_TO_COLOR_ENABLE: Self =
        Self::new("extendedDynamicState3CoverageToColorEnable");
    pub(crate) const EXTENDED_DYNAMIC_STATE3_COVERAGE_TO_COLOR_LOCATION: Self =
        Self::new("extendedDynamicState3CoverageToColorLocation");
    pub(crate) const EXTENDED_DYNAMIC_STATE3_DEPTH_CLAMP_ENABLE: Self =
        Self::new("extendedDynamicState3DepthClampEnable");
    pub(crate) const EXTENDED_DYNAMIC_STATE3_DEPTH_CLIP_ENABLE: Self =
        Self::new("extendedDynamicState3DepthClipEnable");
    pub(crate) const EXTENDED_DYNAMIC_STATE3_DEPTH_CLIP_NEGATIVE_ONE_TO_ONE: Self =
        Self::new("extendedDynamicState3DepthClipNegativeOneToOne");
    pub(crate) const EXTENDED_DYNAMIC_STATE3_EXTRA_PRIMITIVE_OVERESTIMATION_SIZE: Self =
        Self::new("extendedDynamicState3ExtraPrimitiveOverestimationSize");
    pub(crate) const EXTENDED_DYNAMIC_STATE3_LINE_RASTERIZATION_MODE: Self =
        Self::new("extendedDynamicState3LineRasterizationMode");
    pub(crate) const EXTENDED_DYNAMIC_STATE3_LINE_STIPPLE_ENABLE: Self =
        Self::new("extendedDynamicState3LineStippleEnable");
    pub(crate) const EXTENDED_DYNAMIC_STATE3_LOGIC_OP_ENABLE: Self =
        Self::new("extendedDynamicState3LogicOpEnable");
    pub(crate) const EXTENDED_DYNAMIC_STATE3_POLYGON_MODE: Self =
        Self::new("extendedDynamicState3PolygonMode");
    pub(crate) const EXTENDED_DYNAMIC_STATE3_PROVOKING_VERTEX_MODE: Self =
        Self::new("extendedDynamicState3ProvokingVertexMode");
    pub(crate) const EXTENDED_DYNAMIC_STATE3_RASTERIZATION_SAMPLES: Self =
        Self::new("extendedDynamicState3RasterizationSamples");
    pub(crate) const EXTENDED_DYNAMIC_STATE3_RASTERIZATION_STREAM: Self =
        Self::new("extendedDynamicState3RasterizationStream");
    pub(crate) const EXTENDED_DYNAMIC_STATE3_REPRESENTATIVE_FRAGMENT_TEST_ENABLE: Self =
        Self::new("extendedDynamicState3RepresentativeFragmentTestEnable");
    pub(crate) const EXTENDED_DYNAMIC_STATE3_SAMPLE_LOCATIONS_ENABLE: Self =
        Self::new("extendedDynamicState3SampleLocationsEnable");
    pub(crate) const EXTENDED_DYNAMIC_STATE3_SAMPLE_MASK: Self =
        Self::new("extendedDynamicState3SampleMask");
    pub(crate) const EXTENDED_DYNAMIC_STATE3_SHADING_RATE_IMAGE_ENABLE: Self =
        Self::new("extendedDynamicState3ShadingRateImageEnable");
    pub(crate) const EXTENDED_DYNAMIC_STATE3_TESSELLATION_DOMAIN_ORIGIN: Self =
        Self::new("extendedDynamicState3TessellationDomainOrigin");
    pub(crate) const EXTENDED_DYNAMIC_STATE3_VIEWPORT_SWIZZLE: Self =
        Self::new("extendedDynamicState3ViewportSwizzle");
    pub(crate) const EXTENDED_DYNAMIC_STATE3_VIEWPORT_W_SCALING_ENABLE: Self =
        Self::new("extendedDynamicState3ViewportWScalingEnable");
    pub(crate) const EXTENDED_SPARSE_ADDRESS_SPACE: Self = Self::new("extendedSparseAddressSpace");
    pub(crate) const FILL_MODE_NON_SOLID: Self = Self::new("fillModeNonSolid");
    pub(crate) const FLOAT_REPRESENTATION: Self = Self::new("floatRepresentation");
    pub(crate) const FORMAT_RGBA10X6_WITHOUT_Y_CB_CR_SAMPLER: Self =
        Self::new("formatRgba10x6WithoutYCbCrSampler");
    pub(crate) const FRAGMENT_DENSITY_MAP: Self = Self::new("fragmentDensityMap");
    pub(crate) const FRAGMENT_DENSITY_MAP_OFFSET: Self = Self::new("fragmentDensityMapOffset");
    pub(crate) const GEOMETRY_SHADER: Self = Self::new("geometryShader");
    pub(crate) const GEOMETRY_STREAMS: Self = Self::new("geometryStreams");
    pub(crate) const GRAPHICS_PIPELINE_LIBRARY: Self = Self::new("graphicsPipelineLibrary");
    pub(crate) const HOST_IMAGE_COPY: Self = Self::new("hostImageCopy");
    pub(crate) const IMAGE2_D_VIEW_OF3_D: Self = Self::new("image2DViewOf3D");
    pub(crate) const IMAGE_CUBE_ARRAY: Self = Self::new("imageCubeArray");
    pub(crate) const INDEX_TYPE_UINT8: Self = Self::new("indexTypeUint8");
    pub(crate) const INDIRECT_COPY: Self = Self::new("indirectCopy");
    pub(crate) const INVOCATION_MASK: Self = Self::new("invocationMask");
    pub(crate) const LEAST_REPRESENTABLE_VALUE_FORCE_UNORM_REPRESENTATION: Self =
        Self::new("leastRepresentableValueForceUnormRepresentation");
    pub(crate) const LEGACY_DITHERING: Self = Self::new("legacyDithering");
    pub(crate) const LOGIC_OP: Self = Self::new("logicOp");
    pub(crate) const MAINTENANCE5: Self = Self::new("maintenance5");
    pub(crate) const MAINTENANCE6: Self = Self::new("maintenance6");
    pub(crate) const MEMORY_DECOMPRESSION: Self = Self::new("memoryDecompression");
    pub(crate) const MESH_SHADER: Self = Self::new("meshShader");
    pub(crate) const MICROMAP: Self = Self::new("micromap");
    pub(crate) const MULTISAMPLED_RENDER_TO_SINGLE_SAMPLED: Self =
        Self::new("multisampledRenderToSingleSampled");
    pub(crate) const MULTIVIEW: Self = Self::new("multiview");
    pub(crate) const MULTIVIEW_GEOMETRY_SHADER: Self = Self::new("multiviewGeometryShader");
    pub(crate) const MULTIVIEW_MESH_SHADER: Self = Self::new("multiviewMeshShader");
    pub(crate) const MULTIVIEW_TESSELLATION_SHADER: Self = Self::new("multiviewTessellationShader");
    pub(crate) const MULTI_DRAW: Self = Self::new("multiDraw");
    pub(crate) const MULTI_DRAW_INDIRECT: Self = Self::new("multiDrawIndirect");
    pub(crate) const NESTED_COMMAND_BUFFER: Self = Self::new("nestedCommandBuffer");
    pub(crate) const OPTICAL_FLOW: Self = Self::new("opticalFlow");
    pub(crate) const PAGEABLE_DEVICE_LOCAL_MEMORY: Self = Self::new("pageableDeviceLocalMemory");
    pub(crate) const PIPELINE_CREATION_CACHE_CONTROL: Self =
        Self::new("pipelineCreationCacheControl");
    pub(crate) const PIPELINE_EXECUTABLE_INFO: Self = Self::new("pipelineExecutableInfo");
    pub(crate) const PIPELINE_FRAGMENT_SHADING_RATE: Self =
        Self::new("pipelineFragmentShadingRate");
    pub(crate) const PIPELINE_LIBRARY_GROUP_HANDLES: Self =
        Self::new("pipelineLibraryGroupHandles");
    pub(crate) const PIPELINE_PROTECTED_ACCESS: Self = Self::new("pipelineProtectedAccess");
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
    pub(crate) const PROTECTED_MEMORY: Self = Self::new("protectedMemory");
    pub(crate) const PROVOKING_VERTEX_LAST: Self = Self::new("provokingVertexLast");
    pub(crate) const RAY_QUERY: Self = Self::new("rayQuery");
    pub(crate) const RAY_TRACING_MAINTENANCE1: Self = Self::new("rayTracingMaintenance1");
    pub(crate) const RAY_TRACING_MOTION_BLUR: Self = Self::new("rayTracingMotionBlur");
    pub(crate) const RAY_TRACING_PIPELINE: Self = Self::new("rayTracingPipeline");
    pub(crate) const RAY_TRACING_PIPELINE_SHADER_GROUP_HANDLE_CAPTURE_REPLAY: Self =
        Self::new("rayTracingPipelineShaderGroupHandleCaptureReplay");
    pub(crate) const RAY_TRACING_PIPELINE_SHADER_GROUP_HANDLE_CAPTURE_REPLAY_MIXED: Self =
        Self::new("rayTracingPipelineShaderGroupHandleCaptureReplayMixed");
    pub(crate) const RAY_TRACING_PIPELINE_TRACE_RAYS_INDIRECT: Self =
        Self::new("rayTracingPipelineTraceRaysIndirect");
    pub(crate) const RAY_TRACING_PIPELINE_TRACE_RAYS_INDIRECT2: Self =
        Self::new("rayTracingPipelineTraceRaysIndirect2");
    pub(crate) const RAY_TRACING_POSITION_FETCH: Self = Self::new("rayTracingPositionFetch");
    pub(crate) const RAY_TRAVERSAL_PRIMITIVE_CULLING: Self =
        Self::new("rayTraversalPrimitiveCulling");
    pub(crate) const RECTANGULAR_LINES: Self = Self::new("rectangularLines");
    pub(crate) const REPRESENTATIVE_FRAGMENT_TEST: Self = Self::new("representativeFragmentTest");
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
    pub(crate) const SHADER_OBJECT: Self = Self::new("shaderObject");
    pub(crate) const SHADER_STORAGE_IMAGE_MULTISAMPLE: Self =
        Self::new("shaderStorageImageMultisample");
    pub(crate) const SHADER_TILE_IMAGE_COLOR_READ_ACCESS: Self =
        Self::new("shaderTileImageColorReadAccess");
    pub(crate) const SHADER_TILE_IMAGE_DEPTH_READ_ACCESS: Self =
        Self::new("shaderTileImageDepthReadAccess");
    pub(crate) const SHADER_TILE_IMAGE_STENCIL_READ_ACCESS: Self =
        Self::new("shaderTileImageStencilReadAccess");
    pub(crate) const SHADING_RATE_IMAGE: Self = Self::new("shadingRateImage");
    pub(crate) const SMOOTH_LINES: Self = Self::new("smoothLines");
    pub(crate) const SPARSE_IMAGE_FLOAT32_ATOMICS: Self = Self::new("sparseImageFloat32Atomics");
    pub(crate) const SPARSE_IMAGE_FLOAT32_ATOMIC_ADD: Self =
        Self::new("sparseImageFloat32AtomicAdd");
    pub(crate) const SPARSE_IMAGE_FLOAT32_ATOMIC_MIN_MAX: Self =
        Self::new("sparseImageFloat32AtomicMinMax");
    pub(crate) const SPARSE_IMAGE_INT64_ATOMICS: Self = Self::new("sparseImageInt64Atomics");
    pub(crate) const SUBGROUP_SIZE_CONTROL: Self = Self::new("subgroupSizeControl");
    pub(crate) const SUBPASS_SHADING: Self = Self::new("subpassShading");
    pub(crate) const SWAPCHAIN_MAINTENANCE1: Self = Self::new("swapchainMaintenance1");
    pub(crate) const TASK_SHADER: Self = Self::new("taskShader");
    pub(crate) const TESSELLATION_SHADER: Self = Self::new("tessellationShader");
    pub(crate) const TEXTURE_BLOCK_MATCH: Self = Self::new("textureBlockMatch");
    pub(crate) const TEXTURE_SAMPLE_WEIGHTED: Self = Self::new("textureSampleWeighted");
    pub(crate) const TRANSFORM_FEEDBACK: Self = Self::new("transformFeedback");
    pub(crate) const VARIABLE_POINTERS: Self = Self::new("variablePointers");
    pub(crate) const VARIABLE_POINTERS_STORAGE_BUFFER: Self =
        Self::new("variablePointersStorageBuffer");
    pub(crate) const VERTEX_INPUT_DYNAMIC_STATE: Self = Self::new("vertexInputDynamicState");
    pub(crate) const VIDEO_MAINTENANCE1: Self = Self::new("videoMaintenance1");
}

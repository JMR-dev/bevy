//! The features this crate asks a device for. The compiler checks each
//! name against the generated tables.

use crate::capabilities::capability::Feature;

impl Feature {
    pub(crate) const ATTACHMENT_FRAGMENT_SHADING_RATE: Self =
        Self::new("attachmentFragmentShadingRate");
    pub(crate) const DESCRIPTOR_BINDING_STORAGE_BUFFER_UPDATE_AFTER_BIND: Self =
        Self::new("descriptorBindingStorageBufferUpdateAfterBind");
    pub(crate) const DESCRIPTOR_BINDING_STORAGE_TEXEL_BUFFER_UPDATE_AFTER_BIND: Self =
        Self::new("descriptorBindingStorageTexelBufferUpdateAfterBind");
    pub(crate) const DESCRIPTOR_BINDING_UNIFORM_BUFFER_UPDATE_AFTER_BIND: Self =
        Self::new("descriptorBindingUniformBufferUpdateAfterBind");
    pub(crate) const DESCRIPTOR_BINDING_UNIFORM_TEXEL_BUFFER_UPDATE_AFTER_BIND: Self =
        Self::new("descriptorBindingUniformTexelBufferUpdateAfterBind");
    pub(crate) const DESCRIPTOR_BUFFER: Self = Self::new("descriptorBuffer");
    pub(crate) const FRAGMENT_DENSITY_MAP: Self = Self::new("fragmentDensityMap");
    pub(crate) const MAINTENANCE5: Self = Self::new("maintenance5");
    pub(crate) const MAINTENANCE6: Self = Self::new("maintenance6");
    pub(crate) const MULTIVIEW: Self = Self::new("multiview");
    pub(crate) const MULTIVIEW_GEOMETRY_SHADER: Self = Self::new("multiviewGeometryShader");
    pub(crate) const MULTIVIEW_MESH_SHADER: Self = Self::new("multiviewMeshShader");
    pub(crate) const MULTIVIEW_TESSELLATION_SHADER: Self = Self::new("multiviewTessellationShader");
    pub(crate) const PIPELINE_FRAGMENT_SHADING_RATE: Self =
        Self::new("pipelineFragmentShadingRate");
    pub(crate) const PRIMITIVE_FRAGMENT_SHADING_RATE: Self =
        Self::new("primitiveFragmentShadingRate");
    pub(crate) const PRIMITIVE_FRAGMENT_SHADING_RATE_MESH_SHADER: Self =
        Self::new("primitiveFragmentShadingRateMeshShader");
    pub(crate) const RAY_TRACING_PIPELINE_SHADER_GROUP_HANDLE_CAPTURE_REPLAY: Self =
        Self::new("rayTracingPipelineShaderGroupHandleCaptureReplay");
    pub(crate) const RAY_TRACING_PIPELINE_SHADER_GROUP_HANDLE_CAPTURE_REPLAY_MIXED: Self =
        Self::new("rayTracingPipelineShaderGroupHandleCaptureReplayMixed");
    pub(crate) const ROBUST_BUFFER_ACCESS: Self = Self::new("robustBufferAccess");
    pub(crate) const ROBUST_BUFFER_ACCESS2: Self = Self::new("robustBufferAccess2");
    pub(crate) const SHADER_IMAGE_FLOAT32_ATOMICS: Self = Self::new("shaderImageFloat32Atomics");
    pub(crate) const SHADER_IMAGE_FLOAT32_ATOMIC_ADD: Self =
        Self::new("shaderImageFloat32AtomicAdd");
    pub(crate) const SHADER_IMAGE_FLOAT32_ATOMIC_MIN_MAX: Self =
        Self::new("shaderImageFloat32AtomicMinMax");
    pub(crate) const SHADER_IMAGE_INT64_ATOMICS: Self = Self::new("shaderImageInt64Atomics");
    pub(crate) const SHADING_RATE_IMAGE: Self = Self::new("shadingRateImage");
    pub(crate) const SPARSE_IMAGE_FLOAT32_ATOMICS: Self = Self::new("sparseImageFloat32Atomics");
    pub(crate) const SPARSE_IMAGE_FLOAT32_ATOMIC_ADD: Self =
        Self::new("sparseImageFloat32AtomicAdd");
    pub(crate) const SPARSE_IMAGE_FLOAT32_ATOMIC_MIN_MAX: Self =
        Self::new("sparseImageFloat32AtomicMinMax");
    pub(crate) const SPARSE_IMAGE_INT64_ATOMICS: Self = Self::new("sparseImageInt64Atomics");
    pub(crate) const VARIABLE_POINTERS: Self = Self::new("variablePointers");
    pub(crate) const VARIABLE_POINTERS_STORAGE_BUFFER: Self =
        Self::new("variablePointersStorageBuffer");
}

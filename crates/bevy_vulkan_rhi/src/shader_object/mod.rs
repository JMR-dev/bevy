//! Shader objects (`VK_EXT_shader_object`): shaders compiled one stage at
//! a time, or linked as a set, and bound without a pipeline. Every piece of
//! graphics state is dynamic, so a draw needs it all set.

#[expect(unsafe_code, reason = "views aligned shader binary storage as bytes")]
mod binary;
#[cfg(test)]
#[expect(unsafe_code, reason = "fills aligned storage as a driver does")]
mod binary_tests;
#[cfg(test)]
#[expect(unsafe_code, reason = "records and submits a dispatch")]
mod compute_tests;
#[cfg(test)]
#[expect(
    unsafe_code,
    reason = "records rendering and draws with shader objects"
)]
mod device_tests;
#[expect(unsafe_code, reason = "creates, reads and destroys shader objects")]
mod object;
pub(crate) mod rules;
#[cfg(test)]
mod rules_tests;

pub use self::binary::{BinaryCompatibility, ShaderBinary};
pub(crate) use self::object::shader_object_fns;
pub use self::object::{ShaderObject, ShaderObjectCode, ShaderObjectDesc};

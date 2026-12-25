//! Choosing a stage's entry point the way wgpu does, without the GPU.

use alloc::ffi::CString;
use alloc::string::String;

use crate::shader_interface::EntryInterface;
use crate::shader_translation::EntryPoint;

/// The entry point chosen for a stage.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChosenEntry {
    /// Its name, as Vulkan takes it.
    pub name: CString,
    /// What it needs from the rest of its pipeline.
    pub interface: EntryInterface,
}

/// Why a stage's entry point can't be chosen.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum EntryPointError {
    /// The module has no entry point by that name for the stage.
    #[error("no {stage:?} entry point named {name:?}")]
    NotFound {
        /// The stage.
        stage: naga::ShaderStage,
        /// The name asked for.
        name: String,
    },
    /// No name was given, and the module doesn't have exactly one for the stage.
    #[error("name the {0:?} entry point; the module doesn't have exactly one")]
    Ambiguous(naga::ShaderStage),
    /// The name holds a NUL byte.
    #[error("entry point names can't hold NUL bytes")]
    Nul,
}

/// The entry point for `stage`: `requested` if `known` has it, otherwise the
/// only one `known` has for the stage.
pub fn choose_entry_point(
    known: &[EntryPoint],
    stage: naga::ShaderStage,
    requested: Option<&str>,
) -> Result<ChosenEntry, EntryPointError> {
    let mut candidates = known.iter().filter(|entry| entry.stage == stage);
    let entry = match requested {
        Some(name) => candidates.find(|entry| entry.name == name).ok_or_else(|| {
            EntryPointError::NotFound {
                stage,
                name: String::from(name),
            }
        })?,
        None => match (candidates.next(), candidates.next()) {
            (Some(only), None) => only,
            _ => return Err(EntryPointError::Ambiguous(stage)),
        },
    };
    Ok(ChosenEntry {
        name: CString::new(entry.name.as_str()).map_err(|_| EntryPointError::Nul)?,
        interface: entry.interface.clone(),
    })
}

#[cfg(test)]
mod tests {
    use alloc::string::ToString;

    use super::*;
    use naga::ShaderStage::{Compute, Fragment, Vertex};

    fn entry(stage: naga::ShaderStage, name: &str) -> EntryPoint {
        EntryPoint {
            stage,
            name: name.to_string(),
            interface: EntryInterface::default(),
        }
    }

    #[test]
    fn the_only_entry_point_for_a_stage_is_chosen() {
        let known = [entry(Vertex, "vs"), entry(Fragment, "fs")];
        assert_eq!(
            choose_entry_point(&known, Fragment, None)
                .unwrap()
                .name
                .as_c_str(),
            c"fs"
        );
        assert_eq!(
            choose_entry_point(&known, Compute, None),
            Err(EntryPointError::Ambiguous(Compute))
        );
    }

    #[test]
    fn several_for_a_stage_need_a_name() {
        let known = [entry(Compute, "a"), entry(Compute, "b")];
        assert_eq!(
            choose_entry_point(&known, Compute, None),
            Err(EntryPointError::Ambiguous(Compute))
        );
        assert_eq!(
            choose_entry_point(&known, Compute, Some("b"))
                .unwrap()
                .name
                .as_c_str(),
            c"b"
        );
        assert!(matches!(
            choose_entry_point(&known, Compute, Some("c")),
            Err(EntryPointError::NotFound { .. })
        ));
        assert!(matches!(
            choose_entry_point(&known, Vertex, Some("a")),
            Err(EntryPointError::NotFound { .. })
        ));
    }

    #[test]
    fn a_module_without_entry_points_has_none_to_choose() {
        assert_eq!(
            choose_entry_point(&[], Vertex, Some("main")),
            Err(EntryPointError::NotFound {
                stage: Vertex,
                name: "main".to_string(),
            })
        );
        assert_eq!(
            choose_entry_point(&[], Vertex, None),
            Err(EntryPointError::Ambiguous(Vertex))
        );
        let nul = [entry(Vertex, "a\0b")];
        assert_eq!(
            choose_entry_point(&nul, Vertex, Some("a\0b")),
            Err(EntryPointError::Nul)
        );
    }
}

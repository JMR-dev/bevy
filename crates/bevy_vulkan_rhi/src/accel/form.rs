//! What an update must keep of each geometry beyond its kind and count,
//! which [`Shape`](super::Shape) compares.

use ash::vk;

use super::{AccelError, Geometry, Triangles};

/// The parts of one geometry an update can't change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Form {
    flags: vk::GeometryFlagsKHR,
    /// `None` for boxes and instances.
    triangles: Option<TriangleForm>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct TriangleForm {
    format: vk::Format,
    max_vertex: u32,
    index_type: vk::IndexType,
    transformed: bool,
}

impl Form {
    pub(crate) fn new(geometry: &Geometry<'_>) -> Self {
        match geometry {
            Geometry::Triangles(triangles) => Self {
                flags: triangles.flags,
                triangles: Some(TriangleForm::new(triangles)),
            },
            Geometry::Aabbs { flags, .. } | Geometry::Instances { flags, .. } => Self {
                flags: *flags,
                triangles: None,
            },
        }
    }
}

impl TriangleForm {
    fn new(triangles: &Triangles<'_>) -> Self {
        Self {
            format: triangles.format,
            max_vertex: triangles.max_vertex,
            index_type: triangles
                .indices
                .map_or(vk::IndexType::NONE_KHR, |indices| indices.index_type),
            transformed: triangles.transform.is_some(),
        }
    }
}

/// Checks an update of a source built from `previous` keeps those forms.
pub(crate) fn check_update_forms(previous: &[Form], forms: &[Form]) -> Result<(), AccelError> {
    if previous == forms {
        Ok(())
    } else {
        Err(AccelError::Invalid(
            "an update keeps each geometry's flags, format, max vertex, \
             index type and use of a transform",
        ))
    }
}

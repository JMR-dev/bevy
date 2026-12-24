//! How much workgroup memory a shader takes, as Vulkan counts it.
//!
//! Vulkan limits what the variables would take in a buffer laid out by the
//! std430 rules, each aligned to at least 16 bytes. The offsets and strides a
//! shader gives don't count there, nor does naga's 1 byte for a `bool`.

use alloc::vec::Vec;

use naga::{AddressSpace, Module, Scalar, ScalarKind, TypeInner, VectorSize};

/// Bytes of all of `module`'s workgroup variables, with padding. SPIR-V before
/// 1.4 doesn't say which entry point uses which, so all of them count for
/// each. naga must have validated `module`, so that its types are made only of
/// earlier ones.
pub(crate) fn workgroup_memory(module: &Module) -> u64 {
    let layouts = layouts(module);
    module
        .global_variables
        .iter()
        .filter(|(_, variable)| variable.space == AddressSpace::WorkGroup)
        .map(|(_, variable)| layouts[variable.ty.index()])
        .fold(0, |end, layout| {
            next_multiple(end, layout.alignment.max(16)).saturating_add(layout.size)
        })
        .checked_next_multiple_of(16)
        .unwrap_or(u64::MAX)
}

#[derive(Clone, Copy)]
struct Layout {
    size: u64,
    alignment: u64,
}

/// Each type's layout, by its index.
fn layouts(module: &Module) -> Vec<Layout> {
    let mut layouts = Vec::with_capacity(module.types.len());
    for (_, ty) in module.types.iter() {
        layouts.push(layout_from_parts(module, &ty.inner, &layouts));
    }
    layouts
}

/// A type's layout, given the `layouts` of all types before it.
fn layout_from_parts(module: &Module, ty: &TypeInner, layouts: &[Layout]) -> Layout {
    match *ty {
        TypeInner::Scalar(scalar) | TypeInner::Atomic(scalar) => scalar_layout(scalar),
        TypeInner::Vector { size, scalar } => vector_layout(size, scalar),
        TypeInner::Matrix {
            columns,
            rows,
            scalar,
        } => array_layout(vector_layout(rows, scalar), columns as u32),
        TypeInner::Array {
            base,
            size: naga::ArraySize::Constant(length),
            ..
        } => array_layout(layouts[base.index()], length.get()),
        TypeInner::Struct { ref members, .. } => {
            struct_layout(members.iter().map(|member| layouts[member.ty.index()]))
        }
        // Nothing else can be in workgroup memory and has a size known here.
        _ => Layout {
            size: u64::from(ty.try_size(module.to_ctx()).unwrap_or(u32::MAX)),
            alignment: 16,
        },
    }
}

fn scalar_layout(scalar: Scalar) -> Layout {
    let size = match scalar.kind {
        ScalarKind::Bool => 4,
        _ => u64::from(scalar.width),
    };
    Layout {
        size,
        alignment: size,
    }
}

fn vector_layout(components: VectorSize, scalar: Scalar) -> Layout {
    let scalar = scalar_layout(scalar);
    let components = components as u64;
    Layout {
        size: components * scalar.size,
        // Three components are aligned like four.
        alignment: components.next_power_of_two() * scalar.size,
    }
}

fn array_layout(element: Layout, length: u32) -> Layout {
    let stride = next_multiple(element.size, element.alignment);
    Layout {
        size: stride.saturating_mul(u64::from(length)),
        alignment: element.alignment,
    }
}

fn struct_layout(members: impl Iterator<Item = Layout>) -> Layout {
    let packed = Layout {
        size: 0,
        alignment: 1,
    };
    let unpadded = members.fold(packed, |all, member| Layout {
        size: next_multiple(all.size, member.alignment).saturating_add(member.size),
        alignment: all.alignment.max(member.alignment),
    });
    Layout {
        size: next_multiple(unpadded.size, unpadded.alignment),
        ..unpadded
    }
}

/// The first multiple of `alignment` from `bytes` on, or the most there is.
fn next_multiple(bytes: u64, alignment: u64) -> u64 {
    bytes
        .checked_next_multiple_of(alignment)
        .unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_past_64_bits_count_as_the_most() {
        let word = scalar_layout(Scalar::U32);
        let large = array_layout(array_layout(word, u32::MAX), u32::MAX);
        assert_eq!(array_layout(large, 2).size, u64::MAX);
        assert_eq!(struct_layout([large, large].into_iter()).size, u64::MAX);
    }
}

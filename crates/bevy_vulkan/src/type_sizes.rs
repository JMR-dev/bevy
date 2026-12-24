//! Sizes of a shader's types, worked out from what they are made of.
//!
//! naga adds up the offsets and strides a SPIR-V file gives in 32 bits, so a
//! file can make its sizes wrap around to small ones.

use alloc::vec::Vec;

use naga::{Handle, Module, Type, TypeInner};

/// Where `ty` ends in memory, in bytes from its start, by the offsets and
/// strides `module` gives. naga must have validated `module`, so that its
/// types are made only of earlier ones.
pub(crate) fn end_of_type(module: &Module, ty: Handle<Type>) -> u64 {
    ends_of_types(module)[ty.index()]
}

/// Whether a struct in `module` has members past the size naga gave it,
/// which takes offsets that don't fit in 32 bits. naga must have validated
/// `module`, as for [`end_of_type`].
pub(crate) fn has_members_past_their_struct(module: &Module) -> bool {
    let ends = ends_of_types(module);
    module.types.iter().any(|(handle, ty)| match ty.inner {
        TypeInner::Struct { span, .. } => ends[handle.index()] > u64::from(span),
        _ => false,
    })
}

/// Where each type ends, by its index.
fn ends_of_types(module: &Module) -> Vec<u64> {
    let mut ends = Vec::with_capacity(module.types.len());
    for (_, ty) in module.types.iter() {
        ends.push(end_from_parts(module, &ty.inner, &ends));
    }
    ends
}

/// Where a type ends, given the `ends` of all types before it.
fn end_from_parts(module: &Module, ty: &TypeInner, ends: &[u64]) -> u64 {
    match *ty {
        TypeInner::Struct { ref members, .. } => members
            .iter()
            .map(|member| u64::from(member.offset).saturating_add(ends[member.ty.index()]))
            .max()
            .unwrap_or(0),
        TypeInner::Array {
            base,
            size: naga::ArraySize::Constant(length),
            stride,
        } => {
            let last = u64::from(length.get() - 1).saturating_mul(u64::from(stride));
            last.saturating_add(ends[base.index()])
        }
        _ => u64::from(ty.try_size(module.to_ctx()).unwrap_or(u32::MAX)),
    }
}

#[cfg(test)]
mod tests {
    use core::num::NonZeroU32;

    use naga::{Scalar, Span, StructMember, VectorSize};

    use super::*;

    fn add(module: &mut Module, inner: TypeInner) -> Handle<Type> {
        module
            .types
            .insert(Type { name: None, inner }, Span::UNDEFINED)
    }

    /// Adds a struct of members at offsets, with the size naga gives it when
    /// its additions wrap.
    fn add_struct(module: &mut Module, members: &[(u32, Handle<Type>)]) -> Handle<Type> {
        let &(offset, last) = members.last().unwrap();
        let size = module.types[last].inner.size(module.to_ctx());
        let members = members
            .iter()
            .map(|&(offset, ty)| StructMember {
                name: None,
                ty,
                binding: None,
                offset,
            })
            .collect();
        let span = offset.wrapping_add(size);
        add(module, TypeInner::Struct { members, span })
    }

    fn add_vec4(module: &mut Module) -> Handle<Type> {
        add(
            module,
            TypeInner::Vector {
                size: VectorSize::Quad,
                scalar: Scalar::U32,
            },
        )
    }

    #[test]
    fn struct_ends_do_not_wrap() {
        let mut module = Module::default();
        let vec4 = add_vec4(&mut module);
        let inner = add_struct(&mut module, &[(0, vec4), (0xffff_eff0, vec4)]);
        assert_eq!(end_of_type(&module, inner), 0xffff_f000);
        assert!(!has_members_past_their_struct(&module));

        let block = add_struct(&mut module, &[(4096, inner)]);
        assert_eq!(module.types[block].inner.size(module.to_ctx()), 0);
        assert_eq!(end_of_type(&module, block), 1 << 32);
        assert!(has_members_past_their_struct(&module));
    }

    #[test]
    fn arrays_end_with_their_last_element() {
        let mut module = Module::default();
        let base = add_vec4(&mut module);
        let size = naga::ArraySize::Constant(NonZeroU32::new(4).unwrap());
        for (stride, end) in [(32, 112), (16, 64), (1, 19)] {
            let array = add(&mut module, TypeInner::Array { base, size, stride });
            assert_eq!(end_of_type(&module, array), end, "stride {stride}");
        }
    }
}

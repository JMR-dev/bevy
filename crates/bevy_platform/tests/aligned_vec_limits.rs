//! Tests for the limits of [`AlignedVec`]: sizes that no vector can have, allocations that fail,
//! and changes of the capacity that change nothing.

#![cfg(feature = "alloc")]
#![expect(unsafe_code, reason = "`AlignedVec::change_capacity` is unsafe.")]

use bevy_platform::collections::AlignedVec;

fn filled(alignment: usize, bytes: &[u8]) -> AlignedVec {
    let mut vec = AlignedVec::with_capacity(alignment, bytes.len());
    vec.extend_from_slice(bytes);
    vec
}

#[test]
fn elements_can_be_changed_by_index() {
    let mut vec = filled(16, &[1, 2, 3, 4]);
    vec[0] = 5;
    vec[2..].copy_from_slice(&[6, 7]);
    assert_eq!(*vec, [5, 2, 6, 7]);
}

#[test]
fn a_full_vector_does_not_shrink() {
    let mut vec = filled(16, &[1, 2, 3]);
    let before = vec.as_ptr();
    vec.shrink_to_fit();
    assert_eq!((vec.as_ptr(), vec.capacity()), (before, 3));
}

#[test]
fn enough_room_is_not_extended() {
    let mut vec = AlignedVec::with_capacity(16, 10);
    vec.extend_from_slice(&[1, 2, 3]);
    let before = vec.as_ptr();
    vec.reserve_exact(7);
    vec.reserve(7);
    assert_eq!((vec.as_ptr(), vec.capacity()), (before, 10));

    vec.reserve_exact(8);
    assert_eq!(vec.capacity(), 11);
    assert_eq!(*vec, [1, 2, 3]);
}

#[test]
fn capacity_changes_in_both_directions() {
    let mut vec = AlignedVec::new(64);
    // SAFETY: No capacity here is below the length or near the maximum.
    unsafe {
        vec.change_capacity(0);
        assert_eq!(vec.capacity(), 0);

        vec.change_capacity(100);
        vec.extend_from_slice(&[1, 2, 3]);
        vec.change_capacity(5);
        assert_eq!(vec.capacity(), 5);
        assert_eq!(*vec, [1, 2, 3]);

        vec.clear();
        vec.change_capacity(0);
    }
    assert_eq!(vec.capacity(), 0);
    // Without memory, the pointer still has to be aligned.
    assert_eq!(vec.as_ptr().align_offset(64), 0);
    vec.push(4);
    assert_eq!(*vec, [4]);
}

#[test]
#[should_panic(expected = "align must be less than isize::MAX")]
fn the_highest_power_of_two_is_no_alignment() {
    let _ = AlignedVec::new(1 << (usize::BITS - 1));
}

#[test]
#[should_panic(expected = "overflows `isize`")]
fn with_capacity_refuses_too_much() {
    let _ = AlignedVec::with_capacity(16, isize::MAX as usize - 14);
}

#[test]
#[should_panic(expected = "cannot reserve a larger AlignedVec")]
fn reserve_refuses_more_than_the_maximum() {
    AlignedVec::new(16).reserve(isize::MAX as usize - 14);
}

#[test]
#[should_panic(expected = "cannot reserve a larger AlignedVec")]
fn reserve_notices_an_overflow() {
    filled(16, &[1]).reserve(usize::MAX);
}

#[test]
#[should_panic(expected = "cannot reserve a larger AlignedVec")]
fn reserve_exact_notices_an_overflow() {
    filled(16, &[1]).reserve_exact(usize::MAX);
}

/// Not on 32-bit systems, which may have this much memory.
#[cfg(target_pointer_width = "64")]
mod failed_allocations {
    use super::*;
    use std::{env, process::Command};

    /// More than any 64-bit address space holds, and less than the largest capacity.
    const TOO_MUCH: usize = isize::MAX as usize / 2 + 1;

    /// Runs `action` in a process of its own, by starting the test `name` again. It has to end
    /// that process because it can't allocate `size` bytes.
    fn assert_fails_to_allocate(name: &str, size: usize, action: fn()) {
        const CHILD: &str = "BEVY_PLATFORM_TEST_IS_CHILD";
        if env::var_os(CHILD).is_some() {
            action();
            return;
        }
        let name = format!("failed_allocations::{name}");
        let output = Command::new(env::current_exe().unwrap())
            .args(["--exact", &name, "--nocapture"])
            .env(CHILD, "1")
            .output()
            .unwrap();
        let messages = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "{messages}");
        let expected = format!("memory allocation of {size} bytes failed");
        assert!(messages.contains(&expected), "{messages}");
    }

    #[test]
    #[cfg_attr(miri, ignore = "Miri can't start processes.")]
    fn first_allocation_is_reported() {
        assert_fails_to_allocate("first_allocation_is_reported", TOO_MUCH, || {
            drop(AlignedVec::with_capacity(16, TOO_MUCH));
        });
    }

    #[test]
    #[cfg_attr(miri, ignore = "Miri can't start processes.")]
    fn later_allocation_is_reported() {
        assert_fails_to_allocate("later_allocation_is_reported", TOO_MUCH, || {
            AlignedVec::new(16).reserve_exact(TOO_MUCH);
        });
    }

    /// The next power of two would be too much, so `reserve` asks for the maximum instead.
    #[test]
    #[cfg_attr(miri, ignore = "Miri can't start processes.")]
    fn reallocation_is_reported() {
        let largest = isize::MAX as usize - 15;
        assert_fails_to_allocate("reallocation_is_reported", largest, || {
            filled(16, &[1]).reserve(TOO_MUCH);
        });
    }
}

#[cfg(feature = "bytemuck")]
mod bytemuck {
    use super::*;

    #[test]
    fn converts_to_a_vector_and_back_in_place() {
        let mut numbers = Vec::with_capacity(5);
        numbers.extend([0x0201_u16, 0x0403]);
        let place = numbers.as_ptr();

        let bytes = AlignedVec::from(numbers);
        assert_eq!((bytes.len(), bytes.capacity()), (4, 10));

        let numbers: Vec<u16> = bytes.into_vec();
        assert_eq!(numbers, [0x0201, 0x0403]);
        assert_eq!((numbers.as_ptr(), numbers.capacity()), (place, 5));
    }

    #[test]
    #[should_panic(expected = "align_of::<T>() == self.alignment()")]
    fn a_vector_needs_the_same_alignment() {
        let _: Vec<u16> = filled(4, &[1, 2, 3, 4]).into_vec();
    }

    #[test]
    #[should_panic(expected = "self.len().is_multiple_of(size_of::<T>())")]
    fn a_vector_needs_whole_elements() {
        let _: Vec<u16> = filled(2, &[1, 2, 3]).into_vec();
    }

    #[test]
    #[should_panic(expected = "self.capacity().is_multiple_of(size_of::<T>())")]
    fn a_vector_needs_room_for_whole_elements() {
        let mut bytes = AlignedVec::with_capacity(2, 5);
        bytes.extend_from_slice(&[1, 2, 3, 4]);
        let _: Vec<u16> = bytes.into_vec();
    }

    #[test]
    #[should_panic(expected = "align_of::<T>() <= self.alignment()")]
    fn a_mutable_slice_needs_enough_alignment() {
        let _: &mut [u16] = filled(1, &[1, 2]).cast_slice_mut();
    }
}

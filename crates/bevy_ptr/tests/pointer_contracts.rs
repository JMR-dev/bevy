//! Tests of what the pointer types promise about addresses, values and drops.
//!
//! CI also runs them under Miri, which reports undefined behavior that a normal run
//! doesn't show, such as a read through a pointer that isn't aligned.

#![allow(unsafe_code, reason = "unsafe is needed to use the pointer types")]

use bevy_ptr::{deconstruct_moving_ptr, move_as_ptr};
use bevy_ptr::{Aligned, MovingPtr, OwningPtr, Ptr, PtrMut, ThinSlicePtr, Unaligned};

use core::cell::{Cell, UnsafeCell};
use core::mem::MaybeUninit;
use core::panic::AssertUnwindSafe;
use core::ptr::NonNull;

use std::panic::catch_unwind;

/// Counts how often it was dropped, and holds a value to recognize it by.
#[derive(Debug)]
struct Counted<'a> {
    drops: &'a Cell<u32>,
    value: u32,
}

impl<'a> Counted<'a> {
    fn new(drops: &'a Cell<u32>, value: u32) -> Self {
        Self { drops, value }
    }
}

impl Drop for Counted<'_> {
    fn drop(&mut self) {
        self.drops.set(self.drops.get() + 1);
    }
}

/// Counts how often it was dropped, and panics each time.
struct PanicsOnDrop<'a>(&'a Cell<u32>);

impl Drop for PanicsOnDrop<'_> {
    fn drop(&mut self) {
        self.0.set(self.0.get() + 1);
        panic!("dropped");
    }
}

/// Memory whose second byte is at an odd address.
#[repr(C, align(16))]
struct Buffer([MaybeUninit<u8>; 32]);

impl Buffer {
    fn new() -> Self {
        Self([MaybeUninit::uninit(); 32])
    }

    /// A place for a `T` that is only aligned if every address is.
    fn misaligned<T>(&mut self) -> NonNull<T> {
        assert!(size_of::<T>() < size_of::<Self>() && align_of::<T>() > 1);
        NonNull::from(&mut self.0[1..]).cast()
    }
}

/// Moves `value` to a place in `buffer` that isn't aligned for it.
fn move_misaligned<T>(value: T, buffer: &mut Buffer) -> MovingPtr<'_, T, Unaligned> {
    let place = buffer.misaligned::<T>();
    move_as_ptr!(value);
    // SAFETY: `place` is large enough for a `T`, and apart from the value on the stack.
    unsafe { value.to_unaligned().write_to(place.as_ptr()) };
    // SAFETY: `place` holds the value now, and `buffer` stays borrowed.
    unsafe { MovingPtr::new(place) }
}

#[test]
fn erased_pointers_keep_their_address_without_alignment() {
    let mut value = 7_u32;
    let address = &raw const value;

    let ptr = Ptr::from(&value).to_unaligned();
    assert_eq!(ptr.as_ptr().cast(), address);

    let ptr = PtrMut::from(&mut value).to_unaligned();
    assert_eq!(ptr.as_ptr().cast_const().cast(), address);
    // SAFETY: it still points to `value`, a `u32`, which is aligned.
    unsafe { *ptr.deref_mut::<u32>() += 1 };
    assert_eq!(value, 8);

    let read = OwningPtr::make(value, |ptr| {
        // SAFETY: the pointer owns a `u32`.
        unsafe { ptr.to_unaligned().read_unaligned::<u32>() }
    });
    assert_eq!(read, 8);
}

#[test]
fn values_move_through_misaligned_memory() {
    let mut buffer = Buffer::new();
    let erased = OwningPtr::from(move_misaligned(0x0123_4567_89ab_cdef_u64, &mut buffer));
    // SAFETY: the pointer owns a `u64`.
    let read = unsafe { erased.read_unaligned::<u64>() };
    assert_eq!(read, 0x0123_4567_89ab_cdef);
}

#[test]
fn only_an_aligned_pointer_becomes_aligned_again() {
    let drops = Cell::new(0);
    let value = Counted::new(&drops, 1);
    move_as_ptr!(value);
    let aligned = MovingPtr::<_, Aligned>::try_from(value.to_unaligned()).unwrap();
    assert_eq!(aligned.value, 1);
    drop(aligned);
    assert_eq!(drops.get(), 1);

    let mut buffer = Buffer::new();
    let misaligned = move_misaligned(Counted::new(&drops, 2), &mut buffer);
    let refused = MovingPtr::<_, Aligned>::try_from(misaligned).unwrap_err();
    // The value comes back undropped
    assert_eq!(drops.get(), 1);
    assert_eq!(refused.read().value, 2);
    assert_eq!(drops.get(), 2);
}

#[test]
fn offsets_reach_every_element_of_an_allocation() {
    const SIZE: usize = size_of::<u32>();
    let mut values = [10_u32, 11, 12, 13];

    let first = Ptr::from(&values);
    // SAFETY: each offset stays within `values` and leads to one of its elements.
    unsafe {
        let last = first.byte_add(3 * SIZE);
        assert_eq!(*last.deref::<u32>(), 13);
        assert_eq!(*last.byte_offset(-2 * SIZE as isize).deref::<u32>(), 11);
    }

    // SAFETY: as above, and only one pointer is used at a time.
    unsafe {
        let last = PtrMut::from(&mut values).byte_add(3 * SIZE);
        *last.byte_offset(-(SIZE as isize)).deref_mut::<u32>() = 22;
    }
    assert_eq!(values, [10, 11, 22, 13]);

    OwningPtr::make(values, |first| {
        // SAFETY: as above, and a `u32` may be read without dropping the array.
        let third = unsafe { first.byte_add(3 * SIZE).byte_offset(-(SIZE as isize)) };
        // SAFETY: the pointer leads to a `u32`.
        assert_eq!(unsafe { third.read::<u32>() }, 22);
    });
}

#[test]
fn an_owning_pointer_drops_only_when_told_to() {
    let drops = Cell::new(0);

    let read = OwningPtr::make(Counted::new(&drops, 3), |ptr| {
        // SAFETY: the pointer owns a `Counted`.
        unsafe { ptr.read::<Counted>() }
    });
    assert_eq!((read.value, drops.get()), (3, 0));
    drop(read);
    assert_eq!(drops.get(), 1);

    // SAFETY: the pointer owns a `Counted`.
    OwningPtr::make(Counted::new(&drops, 4), |ptr| unsafe {
        ptr.drop_as::<Counted>();
    });
    assert_eq!(drops.get(), 2);

    // SAFETY: the pointer owns a `Counted`.
    OwningPtr::make(Counted::new(&drops, 5), |ptr| unsafe {
        drop(ptr.cast::<Counted>());
    });
    assert_eq!(drops.get(), 3);

    // An erased pointer can't know what to drop
    OwningPtr::make(Counted::new(&drops, 6), |_ptr| {});
    assert_eq!(drops.get(), 3);
}

#[test]
fn a_moving_pointer_drops_its_value_once() {
    let drops = Cell::new(0);

    let dropped = Counted::new(&drops, 1);
    move_as_ptr!(dropped);
    drop(dropped);
    assert_eq!(drops.get(), 1);

    let read = Counted::new(&drops, 2);
    move_as_ptr!(read);
    let read = read.read();
    assert_eq!((read.value, drops.get()), (2, 1));
    drop(read);
    assert_eq!(drops.get(), 2);

    let mut buffer = Buffer::new();
    drop(move_misaligned(Counted::new(&drops, 3), &mut buffer));
    assert_eq!(drops.get(), 3);
}

#[test]
fn writing_drops_nothing_and_assigning_drops_the_old_value() {
    let old_drops = Cell::new(0);
    let new_drops = Cell::new(0);

    let mut place = MaybeUninit::new(Counted::new(&old_drops, 1));
    let written = Counted::new(&new_drops, 2);
    move_as_ptr!(written);
    // SAFETY: `place` is valid for writes, aligned, and apart from the value on the stack.
    unsafe { written.write_to(place.as_mut_ptr()) };
    assert_eq!((old_drops.get(), new_drops.get()), (0, 0));

    // SAFETY: a value was just written there.
    let mut place = unsafe { place.assume_init() };
    let mut buffer = Buffer::new();
    move_misaligned(Counted::new(&old_drops, 3), &mut buffer).assign_to(&mut place);
    assert_eq!((old_drops.get(), new_drops.get()), (0, 1));
    assert_eq!(place.value, 3);
    drop(place);
    assert_eq!((old_drops.get(), new_drops.get()), (1, 1));
}

#[test]
fn a_panicking_destructor_runs_once() {
    let drops = Cell::new(0);

    let panicked = catch_unwind(AssertUnwindSafe(|| {
        let value = PanicsOnDrop(&drops);
        move_as_ptr!(value);
        drop(value);
    }));
    assert!(panicked.is_err());
    assert_eq!(drops.get(), 1);

    let panicked = catch_unwind(AssertUnwindSafe(|| {
        let mut buffer = Buffer::new();
        drop(move_misaligned(PanicsOnDrop(&drops), &mut buffer));
    }));
    assert!(panicked.is_err());
    assert_eq!(drops.get(), 2);

    let panicked = catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: the pointer owns a `PanicsOnDrop`.
        OwningPtr::make(PanicsOnDrop(&drops), |ptr| unsafe {
            ptr.drop_as::<PanicsOnDrop>();
        });
    }));
    assert!(panicked.is_err());
    assert_eq!(drops.get(), 3);
}

#[test]
fn fields_move_out_and_drop_one_by_one() {
    struct Pair<'a> {
        first: Counted<'a>,
        second: Counted<'a>,
    }

    let first_drops = Cell::new(0);
    let second_drops = Cell::new(0);
    let pair = Pair {
        first: Counted::new(&first_drops, 1),
        second: Counted::new(&second_drops, 2),
    };
    move_as_ptr!(pair);

    let (rest, first) = MovingPtr::partial_move(pair, |pair| {
        deconstruct_moving_ptr!({
            let Pair { first, second } = pair;
        });
        core::mem::forget(second);
        first.read()
    });
    assert_eq!((first_drops.get(), second_drops.get()), (0, 0));

    deconstruct_moving_ptr!({
        let MaybeUninit::<Pair> { first: _, second } = rest;
    });
    // SAFETY: `second` was forgotten above and not moved out, so it is still initialized.
    let second = unsafe { second.assume_init() };
    assert_eq!(second.value, 2);
    drop(second);
    assert_eq!((first_drops.get(), second_drops.get()), (0, 1));
    drop(first);
    assert_eq!((first_drops.get(), second_drops.get()), (1, 1));
}

#[test]
fn thin_slices_give_back_what_they_were_made_from() {
    let values = [1_u32, 2, 3, 4];
    let thin = ThinSlicePtr::from(values.as_slice());
    // SAFETY: every index and length is within `values`, which nothing changes.
    unsafe {
        assert_eq!(*thin.get_unchecked(3), 4);
        assert_eq!(thin.as_slice_unchecked(4), values);
        assert_eq!(thin.as_slice_unchecked(2), [1, 2]);
        assert_eq!(thin.slice_unchecked(1..3), [2, 3]);
        assert_eq!(thin.slice_unchecked(4..4), []);
    }

    let empty = ThinSlicePtr::<u32>::from([].as_slice());
    // SAFETY: a length of zero is within any slice.
    assert_eq!(unsafe { empty.as_slice_unchecked(0) }, []);
}

#[test]
fn thin_slices_of_cells_can_be_written_through() {
    let cells = [1_u32, 2, 3, 4].map(UnsafeCell::new);
    let thin = ThinSlicePtr::from(cells.as_slice());
    // SAFETY: the lengths are within `cells`, and each slice is gone before the next.
    unsafe {
        thin.as_mut_slice_unchecked(4)[0] = 10;
        thin.as_mut_slice_unchecked(2)[1] = 20;
        thin.slice_mut_unchecked(2..4).copy_from_slice(&[30, 40]);
        assert_eq!(thin.cast().as_slice_unchecked(4), [10, 20, 30, 40]);
    }
    assert_eq!(cells.map(UnsafeCell::into_inner), [10, 20, 30, 40]);
}

# Reflection of `Moment`

**File:** `crates/bevy_time/src/moment.rs`

## What differs, and why

`Moment` ignores its marker field in reflection, and clones it.
In upstream, the derive of `Reflect` demands that `PhantomData<C>` is reflectable, which it never is.
So no `Moment` implements `Reflect` there, and neither can a component that holds one.

## In a merge

Keep the attribute on `boo`, unless upstream has fixed it too.
The tests in `src/tests/reflection.rs` don't compile without it.

## Goes away when

Upstream makes `Moment` or `PhantomData` reflectable.

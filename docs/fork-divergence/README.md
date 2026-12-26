# Differences from upstream Bevy

This fork merges changes from [upstream Bevy](https://github.com/bevyengine/bevy), but doesn't send any back.
Each file here describes one significant difference, for whoever resolves the next merge.
What new code in the fork has to avoid is in the [rules for this fork's code](../fork-code-rules.md).

## When to add or change an entry

A pull request that changes one of upstream's files adds an entry, or updates the one that covers it, if at least one of these holds:

- An upstream change to the same code would conflict, and the right resolution isn't obvious.
- Behavior or public API differs from upstream.
- Code was moved, so that upstream's changes to the old place have to be applied by hand.

New files that upstream doesn't have need no entry of their own. Name them in the entry for the change they belong to.

## What an entry holds

Use one file for each difference, so that pull requests don't conflict with each other.

- **Files:** which of upstream's files differ.
- **What differs**, and **why**.
- **In a merge:** which side to keep, what to apply by hand, and how to check the result.
- **Goes away when:** what would make the difference unnecessary, if anything would.

## Entries

- [Browser tests](browser-tests.md)
- [Color conversions](color-conversions.md)
- [Computed states with a tuple source](computed-states-from-tuples.md)
- [Curves and shapes](curves-and-shapes.md)
- [Diagnostics](diagnostics.md)
- [GitHub workflows](github-workflows.md)
- [Incremental UI layout](incremental-ui-layout.md)
- [Input and window](input-and-window.md)
- [`Once` and `OnceLock` without `std`](platform-without-std.md)
- [Reflection of `Moment`](moment-reflection.md)
- [Renderer tests without a GPU](renderer-tests.md)
- [Specialization of 2D meshes and wireframes](2d-specialization.md)
- [Textures in `let`](textures-in-let.md)
- [Threads in transform propagation](transform-threads.md)
- [`Transform::align` with opposite second axes](transform-align.md)
- [Vulkan backend](vulkan-backend.md)
- [WESL compilation](wesl-compilation.md)

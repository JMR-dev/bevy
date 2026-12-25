---
title: "Computed states with a tuple of source states follow `ALLOW_SAME_STATE_TRANSITIONS`"
pull_requests: []
---

A computed state whose `SourceStates` is a tuple now follows
`ComputedStates::ALLOW_SAME_STATE_TRANSITIONS`, as one with a single source
state does. Until now it behaved as if the constant were `false`.

The constant is `true` by default. If a source state changes and `compute`
returns the same value as before, `OnExit` and `OnEnter` run again for that
value. The state-scoped components, such as `DespawnOnExit`, act on that
transition too, and state-scoped messages are cleared.

To keep the previous behavior, set the constant to `false`:

```rust
impl ComputedStates for Tutorial {
    type SourceStates = (TutorialState, InGame);

    // Add this:
    const ALLOW_SAME_STATE_TRANSITIONS: bool = false;

    fn compute(sources: (TutorialState, InGame)) -> Option<Self> {
        // ...
    }
}
```

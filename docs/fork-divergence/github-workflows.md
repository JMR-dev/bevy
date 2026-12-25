# GitHub workflows

**Files:** `.github/workflows/ci.yml`, `.github/workflows/update-caches.yml`, `.github/workflows/dependencies.yml`,
`.github/dependabot.yml`, `deny.toml`, `tools/ci/src/commands/test.rs`, `docs/linters.md`.

New files that belong to this: `.github/scripts/miri-tests.sh`, `crates/bevy_ptr/tests/pointer_contracts.rs`.

## What differs

In `ci.yml`:

- The tests go on for the other systems if they fail on one (`fail-fast: false`).
- `rumdl` checks the markdown instead of super-linter, and skips generated pages.
- It can be started by hand, to test the main branch. The markdown job checks nothing then, since it only looks at changes.
- Miri runs in several jobs on Linux instead of one on macOS. The job `miri` only checks that all of them passed.
  They also run the tests of `bevy_ptr`, which upstream tests under Miri only as far as `bevy_ecs` uses it.

In `tools/ci`, the command `test` also tests `bevy_platform` with its feature `rayon`, which nothing in the workspace turns on.
The run always checks that the crate builds with the feature on all three systems, and that its other tests still pass.
It checks what the feature adds, parallel iteration over `HashMap` and `HashSet`, only as far as the crate has tests for that.
Another run tests the crate without its default features, which no other crate builds it with.

In `update-caches.yml`:

- It builds caches of this repository, not of upstream's.
- It builds three of upstream's twelve, once a day or by hand, and not after each push to the main branch.
- It builds the whole workspace as the test job does, and leaves Bevy's own crates out of the cache. Upstream builds only the `bevy` package, whose dependencies have other features, so the test job built most of them again.

In `dependencies.yml` and `deny.toml`:

- No second version of `naga`, `wgpu-types` or `wgsl-types` is allowed.
- The check for bans runs a second time for `bevy_vulkan`, because it only sees what the `bevy` package depends on.

In `dependabot.yml`, `wesl` and `wgsl-types` are updated together, since `bevy_shader` pins both to the same exact version.

## Why

This repository belongs to a personal account. That has no merge queue, runs at most five macOS jobs at once, and gets 10 GB for caches.
The three caches are for the slowest jobs. Those for the others take only a minute or two without one.

Miri interprets a program on one processor, so upstream's job uses one of the runner's, for over half an hour.
Upstream moved it to macOS because it was about two minutes faster there. Here it decided how long a pull request takes.
`miri-tests.sh` starts one process for each processor, and the unit tests run on three runners.
What that loses is Miri's view of the standard library's code for macOS, and of code for ARM processors, such as in `hashbrown`.
`bevy_ecs` itself has no code for only one system or processor.

`bevy_vulkan` and `bevy_shader` name the crates of wgpu and wesl themselves. After an update, they could go on with an old
version beside the new one, and translate shaders with another `naga` than the rest of the engine.

## What never runs here

Upstream runs some jobs only in its merge queue: those for iOS, Android and browsers, for builds without default features, and for unused dependencies.
They are in `validation-jobs.yml`, and GitHub shows them as skipped. Starting `ci.yml` by hand doesn't run them either.
For browsers, `web-graphics.yml` compares images of thirteen examples instead, as [Browser tests](browser-tests.md) describes.

## In a merge

- Keep upstream's new jobs, pinned versions and changed commands, but for these:
  - In `ci.yml`, keep `fail-fast: false`, `workflow_dispatch`, the steps with `rumdl` and the jobs for Miri.
    If upstream changes its job `miri`, change the command and flags in `miri-tests.sh`.
  - In `update-caches.yml`, don't take over new entries of the matrix, and keep it off `push`.
- If `check-bans` fails after an update of wgpu, raise the versions in `crates/bevy_vulkan/Cargo.toml` too.
  If upstream itself has two versions for a while, take the crate out of `deny.toml` until that is over.
- GitHub turned `update-caches.yml` off in the fork, since it has a schedule. It has to be enabled there once.
- The ruleset for the main branch names the checks that must pass. If upstream renames or removes a job, change the ruleset too, or no pull request can be merged.
- `vulkan-device-tests` and `check-bans` aren't in the ruleset, so a pull request can be merged although they fail:
  - `vulkan-device-tests` is new. Add it once it has been green for a while.
  - `check-bans` can't be in it. Its workflow only runs if a `Cargo.toml` or `deny.toml` changed, and the ruleset would wait forever for a check that never reports.

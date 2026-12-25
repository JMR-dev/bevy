# GitHub workflows

**Files:** `.github/workflows/ci.yml`, `.github/workflows/update-caches.yml`, `docs/linters.md`.

## What differs

In `ci.yml`:

- The tests go on for the other systems if they fail on one (`fail-fast: false`).
- `rumdl` checks the markdown instead of super-linter, and skips generated pages.
- It can be started by hand, to test the main branch. The markdown job checks nothing then, since it only looks at changes.

In `update-caches.yml`:

- It builds caches of this repository, not of upstream's.
- It builds three of upstream's twelve, once a day or by hand, and not after each push to the main branch.
- It builds the whole workspace as the test job does, and leaves Bevy's own crates out of the cache. Upstream builds only the `bevy` package, whose dependencies have other features, so the test job built most of them again.

## Why

This repository belongs to a personal account. That has no merge queue, runs at most five macOS jobs at once, and gets 10 GB for caches.
The three caches are for the slowest jobs. Those for the others take only a minute or two without one.

## What never runs here

Upstream runs some jobs only in its merge queue: those for iOS, Android and browsers, for builds without default features, and for unused dependencies.
They are in `validation-jobs.yml`, and GitHub shows them as skipped. Starting `ci.yml` by hand doesn't run them either.
For browsers, `web-graphics.yml` compares images of twelve examples instead, as [Browser tests](browser-tests.md) describes.

## In a merge

- Keep upstream's new jobs, pinned versions and changed commands, but for these:
  - In `ci.yml`, keep `fail-fast: false`, `workflow_dispatch` and the steps with `rumdl`.
  - In `update-caches.yml`, don't take over new entries of the matrix, and keep it off `push`.
- GitHub turned `update-caches.yml` off in the fork, since it has a schedule. It has to be enabled there once.
- The ruleset for the main branch names the checks that must pass. If upstream renames or removes a job, change the ruleset too, or no pull request can be merged.

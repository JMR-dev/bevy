# Browser tests

**Files:** `.github/start-wasm-example/`, `tools/build-wasm-example/src/main.rs`, `.github/dependabot.yml`, and the job `run-examples-on-wasm` in `.github/workflows/validation-jobs.yml`.

## What differs

- pnpm installs and starts Playwright, not npm. `pnpm-lock.yaml` replaces `package-lock.json`, and `package.json` pins the version of pnpm.
- The CI installs the version of `wasm-bindgen-cli` that matches the crate Cargo resolved, not the newest one.
- The steps for both are actions, `install-playwright` and `install-wasm-bindgen` in `.github/actions/`. They install Chromium and Firefox, but not WebKit, which no job uses.
- `build-wasm-example` has two more options, `--ci-testing-config` and `--out-dir`.
- Dependabot also updates `.github/start-wasm-example` and the actions in `.github/actions/`.
- `.github/workflows/web-graphics.yml` is new. It runs one example in both browsers on pull requests that can affect graphics there.

## Why

Upstream tests examples in browsers only in its merge queue, which this repository can't have.
The lockfile and the matching version of `wasm-bindgen-cli` keep a new release of a tool from breaking pull requests that have nothing to do with it.

## In a merge

- Delete `package-lock.json` if the merge brings it back. If upstream changed `package.json`, take over the new versions, run `pnpm install` in that folder, and commit `pnpm-lock.yaml`.
- In `validation-jobs.yml`, keep the two actions, and take over upstream's other changes to the job. A change to how it installs the tools belongs in the actions.
- `example-showcase` moves files out of `examples/wasm/target`, so that has to stay the default of `--out-dir`.
- `.github/scripts/web-graphics-changes.sh` lists the crates that matter for graphics in a browser. It fails if one of them is gone, but a new crate has to be added by hand.
- To check the result, serve `examples/wasm` on port 8000 and run the last command of `web-graphics.yml`, without `xvfb-run` if there is a display.

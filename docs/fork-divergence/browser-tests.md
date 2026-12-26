# Browser tests

**Files:** `.github/start-wasm-example/`, `tools/build-wasm-example/src/main.rs`, `.github/dependabot.yml`, the job `run-examples-on-wasm` in `.github/workflows/validation-jobs.yml`, `crates/bevy_dev_tools/src/ci_testing/`, `examples/testbed/helpers.rs`, `examples/testbed/ui.rs`, `crates/bevy_render/src/settings.rs`, `crates/bevy_core_pipeline/src/mip_generation/mod.rs`, the word `fre` in `typos.toml`, and `loading_ids` in `crates/bevy_asset/src/server/mod.rs`.

## What differs

- pnpm installs and starts Playwright, not npm. `pnpm-lock.yaml` replaces `package-lock.json`, and `package.json` pins the version of pnpm.
- The test in `wasm_example.spec.ts` also fails on uncaught errors and on errors in the console, such as those of shaders that don't compile. Upstream's only waits for the example to finish.
- In CI, `playwright.config.ts` starts Chromium with the software renderer that `images/renderers.ts` sets. Left to itself on a computer without a GPU, Chromium starts with Mesa's and changes to its own shortly after, and a page that already draws loses its WebGL context.
- The CI installs the version of `wasm-bindgen-cli` that matches the crate Cargo resolved, not the newest one.
- The builds for comparing images use a lockfile of their own, `.github/start-wasm-example/images/Cargo.lock`. It is the only one in git.
- The steps for both are actions, `install-playwright` and `install-wasm-bindgen` in `.github/actions/`. They install Chromium and Firefox, but not WebKit. Only the comparison of images uses that, and its container image has all three.
- `build-wasm-example` has three more options, `--ci-testing-config`, `--out-dir` and `--folder-per-example`. It builds all examples in one Cargo call.
- Dependabot also updates `.github/start-wasm-example` and the actions in `.github/actions/`.
- `.github/workflows/web-graphics.yml` is new. On pull requests, it compares what thirteen examples render in browsers with reference images, unless only files changed that can't affect them. It also runs them in Safari on a Mac, once a week too. Two of them run in Chrome on an emulated Android phone, but only once a week or by hand. The README says what that can't tell, and why there is no job for the iPhone. The [README of the tests](../../.github/start-wasm-example/images/README.md) says how to run them, and how to change the references.
- CI testing has a new option, `ready_timeout`. With it, events, time and `FrameCount` wait until assets have loaded and pipelines are compiled. The testbeds then take their images after 20 frames, not 100.
- `AssetServer::loading_ids` is new, and tells CI testing what is still loading.
- The scene `ViewportNode` in `examples/testbed/ui.rs` renders to an RGBA texture. Browsers report an error for upstream's BGRA, which WebGL can't upload.
- With WebGPU, `WgpuSettings::default()` doesn't ask for `TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES`, and generating mipmaps doesn't use subgroups. Without these two changes, no example starts with WebGPU in a browser with a GPU.

## Why

Upstream tests examples in browsers only in its merge queue, which this repository can't have. It compares images with an outside service, and only native ones.
The lockfile and the matching version of `wasm-bindgen-cli` keep a new release of a tool from breaking pull requests that have nothing to do with it.

pnpm 12 writes `pnpm-lock.yaml` as two YAML documents, the first for pnpm itself. On GitHub.com, the dependency graph [reads the packages from the second one](https://docs.github.com/en/code-security/reference/supply-chain-security/supported-ecosystems-and-repositories#pnpm), and Dependabot supports this version of pnpm.

## In a merge

- Delete `package-lock.json` if the merge brings it back. If upstream changed `package.json`, take over the new versions, run `pnpm install` in that folder, and commit `pnpm-lock.yaml`.
- In `validation-jobs.yml`, keep the two actions, and take over upstream's other changes to the job. A change to how it installs the tools belongs in the actions.
- `example-showcase` moves files out of `examples/wasm/target`, so that has to stay the default of `--out-dir`.
- `.github/scripts/web-graphics-changes.sh` lists what can't affect the examples, such as documents and other examples. A change to anything else runs the tests. If a crate on that list becomes a dependency of the examples, take it off.
- After a merge that changes dependencies, run `build.sh` and commit what it changed in its lockfile.
- A merge can change what examples render on purpose. Compare the images on both renderers, look at each one that differs, and make the references again, as the README of the tests says.
- If upstream fixes WebGPU in another way, take its version, and check with `nvidia.sh --project webgpu-chromium`.

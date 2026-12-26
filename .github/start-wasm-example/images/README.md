# Comparing rendered images in browsers

These tests run examples in browsers, and compare the images that they render with references in this folder.
`examples.json` lists the examples, the API each one uses and the browsers it runs in.
A second test compiles shaders at the limits that `crates/bevy_shader/src/wesl_limits.rs` sets for the web.

## Running the tests

You need `jq`, the target `wasm32-unknown-unknown`, `podman` or `docker`, and the `wasm-bindgen` CLI in the version of the crate in this folder's `Cargo.lock`.

```sh
pnpm --dir .github/start-wasm-example install --frozen-lockfile
.github/start-wasm-example/images/build.sh
.github/start-wasm-example/images/software.sh
```

`software.sh` renders on the processor, in Playwright's container image, as CI does.
`nvidia.sh` does the same on an NVIDIA GPU, and needs `pnpm exec playwright install chromium firefox` first. CI doesn't run it.

Both pass their arguments on to Playwright. `--project webgl2-firefox` picks an API and a browser, and `-g tonemapping` an example.
`build.sh webgpu` builds for one API only.

If an image differs, `.github/start-wasm-example/test-results/images` has the reference, the new image and one that marks the difference. CI uploads that folder.

## Safari

Playwright's WebKit isn't Safari: it has no WebGPU, and renders through Mesa. So after these tests, CI runs the same builds in Safari on one of GitHub's Macs, also once a week. `safari/safari.mts` controls it through `safaridriver`.

- Safari has no references of its own, since only GitHub's Macs could make them. Its images may differ a little from Chromium's on an NVIDIA GPU, so this only finds rendering that is clearly wrong.
- Safari doesn't tell its own warnings about misuse of WebGL. The other browsers find that.
- If a page freezes, Safari starts again and the example gets a second try. The atmosphere froze once for an unknown reason, so there it is only a warning if that happens twice.
- A failure doesn't block a pull request. If the summary names a new version of Safari, look there first. If the examples pass with it, change `knownSafari` in `safari.mts`.

## Chrome on Android

Once a week, and when someone starts the workflow by hand, CI also runs two of the WebGL2 examples in Chrome on an emulated Android phone. Pull requests don't. `android/android.mts` starts the emulator, and controls Chrome through its DevTools.

- This finds what breaks in Chrome's code for Android, with a phone's small page and pixel ratio.
- It can't tell how Bevy runs on a real phone. The emulator draws on the processor, so it knows nothing about a phone's graphics chip, its drivers or its memory. Its Chrome has no WebGPU, and no example gets touch input.
- The images may differ more from the references than Safari's, since the emulator draws edges with fewer steps.
- If it fails, the artifact `images-android` has the images, the logs of the emulator and of Android, and what was on the screen. The summary names the version of Chrome, which comes with Google's system image.

There is no such job for the iPhone. In Xcode's simulator, Safari has no WebGPU, and on GitHub's Macs it couldn't even draw a single point with a uniform block of 200 vectors, without Bevy. Safari on the Mac covers most of the same engine. Try again only for a new reason, such as an iOS whose simulator has WebGPU, or faster Macs.

## Changing the references

The references are in `references/<renderer>/<browser>/<API>/<example>/`. Only this writes them:

```sh
.github/start-wasm-example/images/software.sh --update-snapshots
.github/start-wasm-example/images/nvidia.sh --update-snapshots
```

Look at each changed image before you commit it. Without that option, a missing reference fails, and so does one that no example renders.

To add an example, add it to `examples.json`, build it, and run both commands with `-g <example>`. A testbed takes its images by itself, so it needs the config `testbed.ron` instead of `example.ron`.
Its folder also has to be in the list in `.github/scripts/web-graphics-changes.sh`.

A new version of Playwright brings other browsers and another Mesa. Change `package.json`, the lockfile and the digest in `software.sh` together, and make all references again.

## Updating dependencies

A new version of `parley`, `swash`, `wgpu` or `image` can change images. The lockfile of the workspace isn't in git, so `build.sh` uses the `Cargo.lock` in this folder instead.

If a manifest needs a dependency that the lockfile doesn't have, Cargo adds it, and `build.sh` says so. Commit the lockfile with the manifest, for example after a merge from upstream.

Nothing else updates it. Do it on purpose from time to time, in a pull request of its own:

```sh
CARGO_RESOLVER_LOCKFILE_PATH="$PWD/.github/start-wasm-example/images/Cargo.lock" cargo update
```

If `wasm-bindgen` changed, install its CLI in the new version. Then build, compare on both renderers, look at each image that differs, and commit the lockfile together with the new references.

## How the images stay the same

- The configs `example.ron` and `testbed.ron` set `ready_timeout`. Neither time nor frames count until all assets have loaded and all pipelines are compiled, and an example that takes too long fails and names what it waits for.
- Each frame takes the same time, and Bevy takes the image itself, in a fixed frame.
- The canvas is 1280x720 at half a pixel for each pixel of the page. So the images are 640x360, but show the whole layout.
- `renderers.ts` says how to start Chromium, so that it doesn't choose or change its renderer by itself.

Some differences remain, also between processors from Intel and AMD. `playwright.config.ts` has the tolerance for all examples, and `images.spec.ts` those that need more.

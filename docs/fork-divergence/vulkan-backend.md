# Vulkan backend

**Files:** `crates/bevy_inspector/src/observers.rs`, `typos.toml`.

New files that belong to this: everything in `crates/bevy_vulkan/` and `crates/bevy_vulkan_rhi/`,
`.github/workflows/vulkan-device-tests.yml`, and `vulkan-device-tests.sh`, `vulkan-device-tests-install.sh` and `vulkan-device-tests-skips.txt` in `.github/scripts/`.

## What differs

- The workspace has two more crates. Its `crates/*` pattern picks them up, so the root `Cargo.toml` doesn't name them.
- Lists of all crates name them too. So far that is `ENGINE_CRATES` in `observers.rs`.
- The spelling check allows two terms from Vulkan.

## Why

They render through `ash` instead of wgpu. No other crate depends on them.

## In a merge

- Keep both sides of the lists, in alphabetical order.
  The test `the_engine_crate_list_is_sorted_and_matches_the_workspace` in `bevy_inspector` finds a missing name.
- `bevy_vulkan` uses `bevy_shader`, `bevy_material`, `bevy_mesh`, `bevy_extract` and `bevy_window`, so changes to their public API can break it.
- `ci.yml` leaves out the tests that need a Vulkan device. `vulkan-device-tests.yml` runs them on Mesa's software driver, in pull requests and on the main branch.
  On another driver, run them with `cargo test -p bevy_vulkan_rhi -p bevy_vulkan -- --include-ignored`.
- The workflow installs its own version of the Vulkan loader and the validation layer, since Ubuntu's crash.
  A new version can report mistakes that the old one missed, so change it in a pull request of its own.
- The layer is two files of the Vulkan SDK, a download of 367 MB that often takes minutes. The workflow keeps the two in a cache of about 136 MB, whose key has the version.
  GitHub lets a pull request read its own caches and those of the main branch, so only a run that isn't for a pull request saves the layer. That is why the workflow also runs on the main branch.
  Without the cache the job downloads the SDK, as before. With it or without, the two files are checked against checksums in the workflow.
- For a new version, change `VULKAN_VERSION` and the checksums of the loader and of the SDK in the workflow.
  The first run then fails at the layer's checksums, after it has checked the SDK and printed those of the two files. Put them into the workflow too.
- Eleven of the device tests share memory through DMA buffers, which Mesa's software driver makes through `/dev/udmabuf`.
  GitHub's runners have that file, and the workflow lets the tests open it, so `vulkan-device-tests-skips.txt` has no lines for the case that they can't.
  If a runner's kernel loses the file, they skip themselves, and the job fails for the skips that aren't listed.
  A container needs `--device=/dev/udmabuf` to run the script without that failure.

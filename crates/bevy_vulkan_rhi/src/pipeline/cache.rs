//! Pipeline caches, saved to and loaded from a path the caller chooses.
//! Files are wrapped in an envelope checked before the driver reads them,
//! and written atomically.
//!
//! On Unix, only a file's owner can read or write it. On Windows, a file
//! takes the permissions of its folder, so callers should pick one that
//! other users can't write to.

use alloc::sync::Arc;
use alloc::vec::Vec;
use core::hash::{BuildHasher, Hasher};
use core::ptr;
use core::time::Duration;
use std::fs::{self, File, OpenOptions};
use std::hash::RandomState;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{PoisonError, RwLock, RwLockReadGuard};

use ash::vk;

use super::envelope::{self, CacheIdentity, EnvelopeError};
use super::PipelineError;
use crate::device::DeviceShared;
use crate::error::{VkResultExt, VulkanError};

/// How many temporary names a save tries before giving up.
const NAME_ATTEMPTS: usize = 4;

/// How often a save tries to replace a file that Windows won't let go of,
/// and the pause after each try: a second or two in all.
const REPLACE_ATTEMPTS: usize = 100;
const REPLACE_PAUSE: Duration = Duration::from_millis(10);

/// What happened to the file when a cache was loaded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoadOutcome {
    /// The file's contents seeded the cache.
    Loaded,
    /// There was no file; the cache starts empty.
    Missing,
    /// The file was refused; the cache starts empty.
    Discarded(EnvelopeError),
    /// The file couldn't be read; the cache starts empty.
    Unreadable(io::ErrorKind),
}

/// Why a pipeline cache operation failed.
#[derive(Debug, thiserror::Error)]
pub enum PipelineCacheError {
    /// Saving the cache failed.
    #[error("couldn't save the pipeline cache to {path}: {source}")]
    Save {
        /// The destination.
        path: PathBuf,
        /// What failed.
        source: io::Error,
    },
    /// A cache was asked to merge into itself.
    #[error("a pipeline cache can't merge into itself")]
    MergeIntoSelf,
}

/// A pipeline cache.
#[derive(Debug)]
pub struct PipelineCache {
    /// Written to while merging, the one use that needs the cache to itself.
    raw: RwLock<vk::PipelineCache>,
    identity: CacheIdentity,
    device: Arc<DeviceShared>,
}

impl PipelineCache {
    /// An empty cache. Safe code can't seed one with bytes of its own:
    ///
    /// ```compile_fail,E0061
    /// # use bevy_vulkan_rhi::{device::DeviceShared, pipeline::PipelineCache};
    /// # fn seeded(device: &std::sync::Arc<DeviceShared>) {
    /// PipelineCache::new(device, "cache", &[1, 2, 3]);
    /// # }
    /// ```
    pub fn new(device: &Arc<DeviceShared>, name: &str) -> Result<Arc<Self>, VulkanError> {
        // SAFETY: there is no data to vouch for.
        unsafe { Self::with_data(device, name, &[]) }
    }

    /// A cache seeded with `initial_data`; [`Self::load`] does it from a file.
    ///
    /// # Safety
    ///
    /// `initial_data` must be empty, or bytes [`Self::data`] returned, whole
    /// and unchanged. Drivers may trust the contents past the header.
    pub unsafe fn with_data(
        device: &Arc<DeviceShared>,
        name: &str,
        initial_data: &[u8],
    ) -> Result<Arc<Self>, VulkanError> {
        let info = vk::PipelineCacheCreateInfo::default().initial_data(initial_data);
        // SAFETY: the info outlives the call, and the caller vouches for the
        // data.
        let raw = unsafe { device.raw().create_pipeline_cache(&info, None) }
            .during("vkCreatePipelineCache")?;
        let cache = Self {
            raw: RwLock::new(raw),
            identity: identity(device),
            device: device.clone(),
        };
        // SAFETY: the cache was just made on this device.
        unsafe { device.set_object_name(raw, name) }?;
        Ok(Arc::new(cache))
    }

    /// A cache seeded from `path` if the file is there, at most `max_size`
    /// bytes, whole, and made by this device and driver. Otherwise the
    /// cache starts empty and the reason is logged and returned.
    ///
    /// # Safety
    ///
    /// Only parties trusted to run code in this process may be able to
    /// write to `path`. [`Self::save`] sees to that only on Unix; on
    /// Windows it is up to the folder the file is in. The file's hash finds
    /// damage, not forgery: anyone can compute it, and drivers may trust
    /// the contents.
    ///
    /// ```compile_fail,E0133
    /// # use bevy_vulkan_rhi::{device::DeviceShared, pipeline::PipelineCache};
    /// # fn load(device: &std::sync::Arc<DeviceShared>, path: &std::path::Path) {
    /// PipelineCache::load(device, "cache", path, 1 << 20);
    /// # }
    /// ```
    pub unsafe fn load(
        device: &Arc<DeviceShared>,
        name: &str,
        path: &Path,
        max_size: usize,
    ) -> Result<(Arc<Self>, LoadOutcome), VulkanError> {
        let file = match read_capped(path, max_size) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Ok((Self::new(device, name)?, LoadOutcome::Missing));
            }
            Err(error) => {
                tracing::warn!("ignoring pipeline cache {}: {error}", path.display());
                let outcome = match error.kind() {
                    io::ErrorKind::FileTooLarge => LoadOutcome::Discarded(EnvelopeError::TooLarge),
                    kind => LoadOutcome::Unreadable(kind),
                };
                return Ok((Self::new(device, name)?, outcome));
            }
        };
        match envelope::unwrap(&identity(device), &file, max_size) {
            Ok(payload) => {
                // SAFETY: the envelope says this device and driver made the
                // payload and that it's undamaged; the caller vouches that
                // nobody forged it.
                let cache = unsafe { Self::with_data(device, name, payload) }?;
                Ok((cache, LoadOutcome::Loaded))
            }
            Err(error) => {
                tracing::warn!("ignoring pipeline cache {}: {error}", path.display());
                Ok((Self::new(device, name)?, LoadOutcome::Discarded(error)))
            }
        }
    }

    /// The raw handle. [`Self::merge`] needs the cache to itself, so don't
    /// pass the handle to Vulkan while another thread may be merging into
    /// this cache; pipelines made through the RHI see to that themselves.
    pub fn raw(&self) -> vk::PipelineCache {
        *self.read()
    }

    /// The handle, held so that nothing merges into the cache.
    fn read(&self) -> RwLockReadGuard<'_, vk::PipelineCache> {
        self.raw.read().unwrap_or_else(PoisonError::into_inner)
    }

    fn require_on(&self, device: &DeviceShared) -> Result<(), PipelineError> {
        let refusal = PipelineError::Invalid("the pipeline cache is from another device");
        device.require_same(&self.device, refusal)
    }

    /// The driver's cache data.
    pub fn data(&self) -> Result<Vec<u8>, VulkanError> {
        let raw = self.read();
        // SAFETY: the cache is alive, and nothing merges into it meanwhile.
        unsafe { self.device.raw().get_pipeline_cache_data(*raw) }.during("vkGetPipelineCacheData")
    }

    /// Writes the cache to `path` in its envelope: to a new file beside it,
    /// synced, then renamed over `path`.
    ///
    /// On Unix, only the file's owner can read or write it, and the folder
    /// is synced after the rename. On Windows, neither happens: the file
    /// takes its folder's permissions, so pick a folder private to the
    /// user, and a crash soon after may bring back the file it replaced.
    /// While another program holds the file open there, this waits for it, a
    /// second or two at most. Windows gives the same answer when it refuses
    /// for good, as for lack of permission, so that takes as long to fail.
    pub fn save(&self, path: &Path) -> Result<(), VulkanError> {
        let file = envelope::wrap(&self.identity, &self.data()?);
        write_atomically(path, &file).map_err(|source| PipelineCacheError::Save {
            path: path.to_path_buf(),
            source,
        })?;
        Ok(())
    }

    /// `cache`, if any, held for making a pipeline on `device` with it.
    pub(super) fn in_use<'a>(
        cache: Option<&'a Self>,
        device: &DeviceShared,
    ) -> Result<CacheInUse<'a>, PipelineError> {
        let Some(cache) = cache else {
            return Ok(CacheInUse(None));
        };
        cache.require_on(device)?;
        Ok(CacheInUse(Some(cache.read())))
    }

    /// Merges `sources`, caches of the same device, into this cache.
    pub fn merge(&self, sources: &[&PipelineCache]) -> Result<(), VulkanError> {
        // Vulkan takes no empty merges.
        if sources.is_empty() {
            return Ok(());
        }
        if sources.iter().any(|source| ptr::eq(*source, self)) {
            return Err(PipelineCacheError::MergeIntoSelf.into());
        }
        for source in sources {
            source.require_on(&self.device)?;
        }
        let mut sources = sources.to_vec();
        sources.sort_by_key(|source| ptr::from_ref(*source));
        sources.dedup_by(|a, b| ptr::eq(*a, *b));
        // Every merge takes its locks in address order, its target's in its
        // place, so caches merging into each other never block each other.
        let below = sources.partition_point(|source| ptr::from_ref(*source) < ptr::from_ref(self));
        let mut locked: Vec<_> = sources[..below]
            .iter()
            .map(|source| source.read())
            .collect();
        let target = self.raw.write().unwrap_or_else(PoisonError::into_inner);
        locked.extend(sources[below..].iter().map(|source| source.read()));
        let raw: Vec<_> = locked.iter().map(|handle| **handle).collect();
        // SAFETY: the caches are alive, of this device and distinct from
        // the destination, whose lock keeps every other use of it away.
        unsafe { self.device.raw().merge_pipeline_caches(*target, &raw) }
            .during("vkMergePipelineCaches")
    }
}

/// The cache a pipeline is being made with, if any. Nothing merges into
/// it until this drops.
pub(super) struct CacheInUse<'a>(Option<RwLockReadGuard<'a, vk::PipelineCache>>);

impl CacheInUse<'_> {
    /// The handle, null without a cache.
    pub fn raw(&self) -> vk::PipelineCache {
        self.0.as_deref().copied().unwrap_or_default()
    }
}

impl Drop for PipelineCache {
    fn drop(&mut self) {
        let raw = *self.raw.get_mut().unwrap_or_else(PoisonError::into_inner);
        // SAFETY: the last `Arc` is gone; pipeline creation borrows caches
        // only for the call.
        unsafe { self.device.raw().destroy_pipeline_cache(raw, None) };
    }
}

fn identity(device: &DeviceShared) -> CacheIdentity {
    let properties = device.properties();
    CacheIdentity {
        vendor_id: properties.vendor_id,
        device_id: properties.device_id,
        driver_version: properties.driver_version,
        pipeline_cache_uuid: properties.pipeline_cache_uuid,
    }
}

/// Reads `path`, refusing anything but a regular file, and files over
/// `max_size` before and while reading.
pub(super) fn read_capped(path: &Path, max_size: usize) -> io::Result<Vec<u8>> {
    // Checked before opening: opening a named pipe waits for a writer.
    if !fs::metadata(path)?.is_file() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let file = File::open(path)?;
    let too_large = || io::Error::from(io::ErrorKind::FileTooLarge);
    let length = usize::try_from(file.metadata()?.len()).map_err(|_| too_large())?;
    if length > max_size {
        return Err(too_large());
    }
    let mut bytes = Vec::with_capacity(length);
    let limit = u64::try_from(max_size)
        .unwrap_or(u64::MAX)
        .saturating_add(1);
    file.take(limit).read_to_end(&mut bytes)?;
    if bytes.len() > max_size {
        return Err(too_large());
    }
    Ok(bytes)
}

/// Creates a file beside `path` at the first of the temporary names
/// `suffixes` make that isn't taken. On Unix, only its owner can read or
/// write it; on Windows, it takes its folder's permissions. Creating it
/// exclusively means an existing file or link is never followed or
/// overwritten.
pub(super) fn create_beside(
    path: &Path,
    suffixes: impl Iterator<Item = u64>,
) -> io::Result<(PathBuf, File)> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    for suffix in suffixes {
        let mut temporary = path.as_os_str().to_owned();
        temporary.push(format!(".tmp-{suffix:016x}"));
        let temporary = PathBuf::from(temporary);
        match options.open(&temporary) {
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            created => return created.map(|file| (temporary, file)),
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

/// A random number, from the keys the standard library seeds hash maps with.
fn random_suffix() -> u64 {
    RandomState::new().build_hasher().finish()
}

/// Writes `bytes` to a new file beside `path`, syncs it, and renames it
/// over `path`. The new file's name is random, so other saves to `path`,
/// and files left by a process that was killed, don't get in the way.
pub(super) fn write_atomically(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let temporary = write_beside(path, bytes)?;
    if let Err(error) = replace(&temporary, path) {
        remove_temporary(&temporary);
        return Err(error);
    }
    sync_parent(path)
}

/// Writes `bytes` to a new file beside `path`, syncs and closes it, and
/// returns its path. Leaves no file behind when that fails.
///
/// The file is closed here because renaming one that is still open can make
/// Windows refuse other renames to the same path for over 20 seconds.
fn write_beside(path: &Path, bytes: &[u8]) -> io::Result<PathBuf> {
    let suffixes = core::iter::repeat_with(random_suffix).take(NAME_ATTEMPTS);
    let (temporary, mut file) = create_beside(path, suffixes)?;
    if let Err(error) = file.write_all(bytes).and_then(|()| file.sync_all()) {
        remove_temporary(&temporary);
        return Err(error);
    }
    Ok(temporary)
}

/// Removes a file whose save failed. The save's own error matters more, so
/// failing here is only logged.
fn remove_temporary(temporary: &Path) {
    if let Err(error) = fs::remove_file(temporary) {
        tracing::warn!("couldn't remove {}: {error}", temporary.display());
    }
}

/// Renames `temporary` over `path`. Windows refuses that while a program,
/// such as a virus scanner, has either open without sharing it for deletion,
/// so there it is tried again for a while.
fn replace(temporary: &Path, path: &Path) -> io::Result<()> {
    for _ in 1..REPLACE_ATTEMPTS {
        match fs::rename(temporary, path) {
            Err(error) if is_held_open(&error) => std::thread::sleep(REPLACE_PAUSE),
            result => return result,
        }
    }
    fs::rename(temporary, path)
}

/// Whether `error` is what Windows answers for a file held open elsewhere.
/// It gives the same answers for lasting problems, such as permissions.
fn is_held_open(error: &io::Error) -> bool {
    const ERROR_ACCESS_DENIED: i32 = 5;
    const ERROR_SHARING_VIOLATION: i32 = 32;
    let held = [ERROR_ACCESS_DENIED, ERROR_SHARING_VIOLATION];
    cfg!(windows)
        && error
            .raw_os_error()
            .is_some_and(|code| held.contains(&code))
}

/// Syncs the directory holding `path`, so the rename survives a crash. Does
/// nothing on Windows.
fn sync_parent(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        File::open(parent)?.sync_all()?;
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

#[cfg(all(test, windows))]
mod tests {
    use std::fs::{self, OpenOptions};
    use std::os::windows::fs::OpenOptionsExt;
    use std::time::Duration;

    use super::super::cache_tests::scratch;
    use super::replace;

    /// Replaces a file while the one named `held` is open for 100 ms more,
    /// without being shared for deletion.
    fn replace_while_held(held: &str) {
        const FILE_SHARE_READ: u32 = 1;
        let dir = scratch(&format!("cache-replace-{held}"));
        let (temporary, target) = (dir.join("temporary"), dir.join("target"));
        fs::write(&temporary, b"new").unwrap();
        fs::write(&target, b"old").unwrap();
        let mut options = OpenOptions::new();
        options.read(true).share_mode(FILE_SHARE_READ);
        let handle = options.open(dir.join(held)).unwrap();
        fs::rename(&temporary, &target).expect_err("the open file is in the way");
        let result = std::thread::scope(|scope| {
            scope.spawn(move || {
                std::thread::sleep(Duration::from_millis(100));
                drop(handle);
            });
            replace(&temporary, &target)
        });
        let saved = fs::read(&target).unwrap();
        fs::remove_dir_all(&dir).unwrap();
        result.unwrap();
        assert_eq!(saved, b"new");
    }

    #[test]
    fn a_held_target_is_replaced_once_let_go() {
        replace_while_held("target");
    }

    #[test]
    fn a_held_temporary_file_is_moved_once_let_go() {
        replace_while_held("temporary");
    }
}

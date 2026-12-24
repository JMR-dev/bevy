//! Tests for pipeline caches on disk, some of them on a device.

use std::fs;
use std::io;
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::Duration;

#[cfg(unix)]
use super::cache::read_capped;
use super::cache::{create_beside, write_atomically};
use super::{EnvelopeError, LoadOutcome, PipelineCache};
use crate::test_support::test_device;

const CAP: usize = 64 << 20;

/// A fresh directory for one test's files, removed by the test.
pub(super) fn scratch(test: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("bevy-vulkan-rhi-{test}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn temporary_files_skip_names_already_taken() {
    let dir = scratch("cache-names");
    let path = dir.join("pipelines.bin");
    let (left_behind, _) = create_beside(&path, [1].into_iter()).unwrap();
    fs::write(&left_behind, b"partial").unwrap();
    let (created, _) = create_beside(&path, [1, 2].into_iter()).unwrap();
    let all_taken = create_beside(&path, [1, 2].into_iter()).map_err(|error| error.kind());
    let untouched = fs::read(&left_behind).unwrap();
    fs::remove_dir_all(&dir).unwrap();
    assert_ne!(created, left_behind);
    assert_eq!(all_taken.unwrap_err(), io::ErrorKind::AlreadyExists);
    assert_eq!(untouched, b"partial");
}

#[test]
fn threads_save_to_one_path() {
    const THREADS: u8 = 4;
    const SAVES: usize = 20;
    let dir = scratch("cache-threads");
    let path = dir.join("pipelines.bin");
    let failures: Vec<_> = std::thread::scope(|scope| {
        let threads: Vec<_> = (0..THREADS)
            .map(|thread| {
                let path = &path;
                scope.spawn(move || {
                    (0..SAVES)
                        .filter_map(|_| write_atomically(path, &[thread; 4096]).err())
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        threads
            .into_iter()
            .flat_map(|thread| thread.join().unwrap())
            .collect()
    });
    let saved = fs::read(&path).unwrap();
    let files = fs::read_dir(&dir).unwrap().count();
    fs::remove_dir_all(&dir).unwrap();
    assert!(failures.is_empty(), "{}: {failures:?}", failures.len());
    assert_eq!(saved, [saved[0]; 4096], "the file is one thread's, whole");
    assert_eq!(files, 1, "no temporary file is left behind");
}

/// Virus scanners and indexers open new files for a moment, often without
/// letting others replace them meanwhile.
#[cfg(windows)]
#[test]
fn saving_waits_for_a_program_that_holds_the_file() {
    use std::os::windows::fs::OpenOptionsExt;
    const FILE_SHARE_READ: u32 = 1;
    let dir = scratch("cache-held");
    let path = dir.join("pipelines.bin");
    fs::write(&path, b"old").unwrap();
    let mut options = fs::OpenOptions::new();
    options.read(true).share_mode(FILE_SHARE_READ);
    let held = options.open(&path).unwrap();
    let result = std::thread::scope(|scope| {
        scope.spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            drop(held);
        });
        write_atomically(&path, b"new")
    });
    let saved = fs::read(&path).unwrap();
    let files = fs::read_dir(&dir).unwrap().count();
    fs::remove_dir_all(&dir).unwrap();
    result.unwrap();
    assert_eq!(saved, b"new");
    assert_eq!(files, 1, "no temporary file is left behind");
}

#[test]
fn saving_over_a_folder_fails_and_leaves_no_file() {
    let dir = scratch("cache-folder");
    let path = dir.join("pipelines.bin");
    fs::create_dir(&path).unwrap();
    let (sender, saved) = mpsc::channel();
    // Not scoped: a scope would wait forever for a save that never ends.
    std::thread::spawn(move || sender.send(write_atomically(&path, b"new").is_err()));
    let failed = saved.recv_timeout(Duration::from_secs(30));
    let entries = fs::read_dir(&dir).unwrap().count();
    fs::remove_dir_all(&dir).unwrap();
    assert_eq!(failed, Ok(true), "the save ends, with an error");
    assert_eq!(entries, 1, "only the folder is left");
}

#[cfg(unix)]
#[test]
fn reading_a_named_pipe_is_refused_without_waiting() {
    let dir = scratch("cache-pipe");
    let path = dir.join("pipelines.bin");
    let made = std::process::Command::new("mkfifo").arg(&path).status();
    assert!(made.unwrap().success());
    let (sender, read) = mpsc::channel();
    let pipe = path.clone();
    // Not scoped: a scope would wait forever for a thread that is stuck.
    std::thread::spawn(move || sender.send(read_capped(&pipe, CAP).map_err(|e| e.kind())));
    let result = read.recv_timeout(Duration::from_secs(5));
    fs::remove_dir_all(&dir).unwrap();
    let result = result.expect("reading waits for a writer");
    assert_eq!(result, Err(io::ErrorKind::InvalidInput));
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn saves_and_loads_caches_through_the_envelope() {
    let Some(test) = test_device("saves_and_loads_caches_through_the_envelope") else {
        return;
    };
    let dir = scratch("cache-roundtrip");
    let path = dir.join("pipelines.bin");
    // SAFETY: only this test writes to its scratch directory.
    let load = |name, cap| unsafe { PipelineCache::load(&test.device, name, &path, cap) }.unwrap();

    let (cache, outcome) = load("first run", CAP);
    assert_eq!(outcome, LoadOutcome::Missing);
    cache.save(&path).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    assert!(
        fs::read_dir(&dir).unwrap().count() == 1,
        "no temporary file is left behind"
    );

    let (_, outcome) = load("second run", CAP);
    assert_eq!(outcome, LoadOutcome::Loaded);

    let mut bytes = fs::read(&path).unwrap();
    let last = bytes.len() - 1;
    bytes[last] ^= 0x01;
    fs::write(&path, &bytes).unwrap();
    let (tampered, outcome) = load("tampered", CAP);
    assert_eq!(outcome, LoadOutcome::Discarded(EnvelopeError::HashMismatch));
    assert!(
        !tampered.data().unwrap().is_empty(),
        "a discarded file leaves a usable empty cache"
    );

    let (_, outcome) = load("capped", 16);
    assert_eq!(outcome, LoadOutcome::Discarded(EnvelopeError::TooLarge));

    drop((cache, tampered));
    fs::remove_dir_all(&dir).unwrap();
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn merges_caches() {
    let Some(test) = test_device("merges_caches") else {
        return;
    };
    let target = PipelineCache::new(&test.device, "target").unwrap();
    let source = PipelineCache::new(&test.device, "source").unwrap();
    target.merge(&[&source]).unwrap();
    target.merge(&[]).unwrap();
    assert!(
        target.merge(&[&target]).is_err(),
        "a cache can't merge into itself"
    );
    drop((target, source));
    test.finish();
}

/// How long the merging tests let a thread take before calling it stuck.
const STUCK: Duration = Duration::from_secs(30);

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn merging_waits_for_pipelines_made_with_the_cache() {
    let Some(test) = test_device("merging_waits_for_pipelines_made_with_the_cache") else {
        return;
    };
    let target = PipelineCache::new(&test.device, "target").unwrap();
    let source = PipelineCache::new(&test.device, "source").unwrap();
    let (sender, merged) = mpsc::channel();
    let in_use = PipelineCache::in_use(Some(&target), &test.device).unwrap();
    std::thread::scope(|scope| {
        scope.spawn(|| sender.send(target.merge(&[&source])));
        let early = merged.recv_timeout(Duration::from_millis(200));
        drop(in_use);
        assert!(early.is_err(), "merged while a pipeline used the cache");
        merged.recv_timeout(STUCK).unwrap().unwrap();
    });
    drop((target, source));
    test.finish();
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn caches_merge_into_each_other_at_once() {
    const MERGES: usize = 2000;
    let Some(test) = test_device("caches_merge_into_each_other_at_once") else {
        return;
    };
    let first = PipelineCache::new(&test.device, "first").unwrap();
    let second = PipelineCache::new(&test.device, "second").unwrap();
    let (sender, finished) = mpsc::channel();
    for (target, source) in [(&first, &second), (&second, &first)] {
        let (target, source, sender) = (target.clone(), source.clone(), sender.clone());
        // Not scoped: a scope would wait forever for threads that are stuck.
        std::thread::spawn(move || {
            let result = (0..MERGES).try_for_each(|_| target.merge(&[&source, &source]));
            drop((target, source));
            sender.send(result)
        });
    }
    for _ in 0..2 {
        let result = finished.recv_timeout(STUCK);
        result.expect("the merges block each other").unwrap();
    }
    drop((first, second));
    test.finish();
}

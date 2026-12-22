//! Tests for pipeline caches on disk, some of them on a device.

use std::fs;
use std::io;
use std::path::PathBuf;

use super::cache::{create_beside, write_atomically};
use super::{EnvelopeError, LoadOutcome, PipelineCache};
use crate::test_support::test_device;

const CAP: usize = 64 << 20;

/// A fresh directory for one test's files, removed by the test.
fn scratch(test: &str) -> PathBuf {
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

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn saves_and_loads_caches_through_the_envelope() {
    let Some(test) = test_device("saves_and_loads_caches_through_the_envelope") else {
        return;
    };
    let dir = scratch("cache-roundtrip");
    let path = dir.join("pipelines.bin");

    let (cache, outcome) = PipelineCache::load(&test.device, "first run", &path, CAP).unwrap();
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

    let (_, outcome) = PipelineCache::load(&test.device, "second run", &path, CAP).unwrap();
    assert_eq!(outcome, LoadOutcome::Loaded);

    let mut bytes = fs::read(&path).unwrap();
    let last = bytes.len() - 1;
    bytes[last] ^= 0x01;
    fs::write(&path, &bytes).unwrap();
    let (tampered, outcome) = PipelineCache::load(&test.device, "tampered", &path, CAP).unwrap();
    assert_eq!(outcome, LoadOutcome::Discarded(EnvelopeError::HashMismatch));
    assert!(
        !tampered.data().unwrap().is_empty(),
        "a discarded file leaves a usable empty cache"
    );

    let (_, outcome) = PipelineCache::load(&test.device, "capped", &path, 16).unwrap();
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
    let target = PipelineCache::new(&test.device, "target", &[]).unwrap();
    let source = PipelineCache::new(&test.device, "source", &[]).unwrap();
    target.merge(&[&source]).unwrap();
    assert!(
        target.merge(&[&target]).is_err(),
        "a cache can't merge into itself"
    );
    drop((target, source));
    test.finish();
}

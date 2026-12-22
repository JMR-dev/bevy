//! Device tests for releasing finished work on every queue timeline.

use alloc::sync::Arc;
use core::sync::atomic::{AtomicBool, Ordering};
use core::time::Duration;
use std::sync::mpsc;

use super::DeviceShared;
use crate::commands::CommandPool;
use crate::test_fixture::Fixture;
use crate::test_support::test_device;

const WAIT: Duration = Duration::from_secs(10);

/// Submits an empty list that keeps `retained` alive, and waits for the
/// device to finish it without releasing it.
fn finish_holding<T: Send + Sync + 'static>(fixture: &Fixture, retained: T) {
    let mut pool = CommandPool::new(&fixture.timeline, "holding").unwrap();
    let mut recorder = pool.begin().unwrap();
    recorder.retain(Arc::new(retained));
    let list = recorder.finish().unwrap();
    // SAFETY: no semaphores.
    let submission = unsafe { fixture.timeline.submit(vec![list], &[], &[]) }.unwrap();
    assert!(fixture.timeline.wait(submission, WAIT).unwrap());
}

/// Takes a while to drop, as freeing a lot of memory does. Says when it
/// starts, and notes when it is done.
struct SlowToDrop {
    started: mpsc::SyncSender<()>,
    done: Arc<AtomicBool>,
}

impl Drop for SlowToDrop {
    fn drop(&mut self) {
        // The test may have failed and stopped listening.
        let _ = self.started.send(());
        std::thread::sleep(Duration::from_millis(100));
        self.done.store(true, Ordering::Release);
    }
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn releasing_waits_for_what_another_thread_is_releasing() {
    let Some(test) = test_device("releasing_waits_for_what_another_thread_is_releasing") else {
        return;
    };
    let fixture = Fixture::new(&test);
    let (started, dropping) = mpsc::sync_channel(1);
    let done = Arc::new(AtomicBool::new(false));
    let slow = SlowToDrop {
        started,
        done: done.clone(),
    };
    finish_holding(&fixture, slow);
    let released = std::thread::scope(|scope| {
        scope.spawn(|| fixture.timeline.maintain(usize::MAX));
        dropping.recv_timeout(WAIT).unwrap();
        test.device.release_finished();
        done.load(Ordering::Acquire)
    });
    assert!(released, "the other thread was still releasing");
    drop(fixture);
    test.finish();
}

/// Releases finished work while it is being released itself, as a drop
/// that runs out of memory does.
struct ReleasesInDrop {
    device: Arc<DeviceShared>,
    done: Arc<AtomicBool>,
}

impl Drop for ReleasesInDrop {
    fn drop(&mut self) {
        self.device.release_finished();
        self.done.store(true, Ordering::Release);
    }
}

#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn releasing_from_a_drop_gives_up_waiting_for_itself() {
    let Some(test) = test_device("releasing_from_a_drop_gives_up_waiting_for_itself") else {
        return;
    };
    let fixture = Fixture::new(&test);
    let done = Arc::new(AtomicBool::new(false));
    let nested = ReleasesInDrop {
        device: test.device.clone(),
        done: done.clone(),
    };
    finish_holding(&fixture, nested);
    assert_eq!(fixture.timeline.maintain(usize::MAX), 1);
    assert!(done.load(Ordering::Acquire));
    drop(fixture);
    test.finish();
}

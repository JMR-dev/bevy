//! Device test that sparse binds keep their place on the queue's timeline.

use alloc::vec::Vec;
use core::time::Duration;
use std::thread;

use ash::vk;

use super::{PageMemory, RangeBind, SparseBinds, SparseUse};
use crate::buffer::Buffer;
use crate::commands::gate::Gate;
use crate::commands::Submission;
use crate::device_request::DeviceRequest;
use crate::test_fixture::Fixture;
use crate::test_support::test_device_offering;

const WAIT: Duration = Duration::from_secs(10);
/// How long a driver that signals early has to do it.
const EARLY: Duration = Duration::from_millis(100);

/// The submissions have no commands and the caller asks for no waits, so
/// only the timeline's own waits order them.
#[test]
#[ignore = "requires a Vulkan 1.3 device"]
fn binds_and_submissions_finish_in_order() {
    let mut request = DeviceRequest::default();
    request.features.enable_core(|f| f.sparse_binding(true));
    let Some(test) = test_device_offering("binds_and_submissions_finish_in_order", &request) else {
        return;
    };
    let fixture = Fixture::new(&test);
    let timeline = &fixture.timeline;
    let usage = vk::BufferUsageFlags::TRANSFER_DST;
    let whole = SparseUse::default();
    let buffer = Buffer::new_sparse(&test.device, "ordered", (1, usage), whole).unwrap();
    let sparse = buffer.sparse().unwrap();
    let size = sparse.size();
    let count = size.div_ceil(sparse.page_size());
    let block = sparse.allocate(&fixture.allocator, "page", count).unwrap();
    let memory = PageMemory {
        block: &block,
        offset: 0,
    };
    let bind = |range| {
        let binds = SparseBinds {
            buffers: &[(&buffer, &[range])],
            ..SparseBinds::default()
        };
        // SAFETY: nothing uses the buffer, and its memory was allocated for
        // it.
        unsafe { timeline.bind_sparse(&binds, &[], &[]) }.unwrap()
    };
    let submit = |waits: &[_]| {
        // SAFETY: the only wait is for the gate, which this test opens.
        unsafe { timeline.submit(Vec::new(), waits, &[]) }.unwrap()
    };
    let gate = Gate::new(&test);
    let (early, submissions) = thread::scope(|scope| {
        // On its own thread, so the gate opens even if a call blocks on it.
        let submitting = scope.spawn(|| {
            [
                submit(&[gate.wait_info()]),
                bind(RangeBind::new(0, size, memory)),
                submit(&[]),
                bind(RangeBind::unbind(0, size)),
                bind(RangeBind::new(0, size, memory)),
                submit(&[]),
                submit(&[]),
            ]
        });
        thread::sleep(EARLY);
        let early = timeline.completed();
        gate.open();
        (early, submitting.join().unwrap())
    });
    assert_eq!(early.unwrap(), 0, "finished before the first submission");
    let values = submissions.map(Submission::value);
    assert_eq!(values, [1, 2, 3, 4, 5, 6, 7]);
    for submission in submissions {
        assert!(timeline.wait(submission, WAIT).unwrap());
    }
    assert_eq!(timeline.completed().unwrap(), 7);
    assert_eq!(timeline.maintain(usize::MAX), 7);
    drop((gate, buffer, block, fixture));
    test.finish();
}

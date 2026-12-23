//! One queue's timeline semaphore, the submissions on it, and the resources
//! they keep alive.

use alloc::collections::VecDeque;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::any::Any;
use core::sync::atomic::{AtomicU64, Ordering};
use core::time::Duration;
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Instant;

use ash::vk;
use tracing::{debug, error};

use super::labels::LabelDepth;
use super::recorder::CommandList;
use super::secondary::ListKind;
use super::CommandError;
use crate::device::{DeviceShared, Queue};
use crate::diagnostics::{is_device_lost, queue_checkpoints};
use crate::error::{VkResultExt, VulkanError};
use crate::memory::MemoryError;
use crate::queue_selection::QueueRole;

/// How long `Drop` waits for the last submission before waiting for the
/// whole device instead.
const DROP_WAIT: Duration = Duration::from_secs(5);

/// Names one timeline for as long as the process runs. Its semaphore can't:
/// drivers give a dropped timeline's handle to the next one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct TimelineId(u64);

impl TimelineId {
    /// An ID no other timeline has.
    fn next() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        Self(NEXT.fetch_add(1, Ordering::Relaxed))
    }
}

/// A submission's place on its timeline.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Submission {
    timeline: TimelineId,
    value: u64,
}

impl Submission {
    /// The timeline value the submission signals when it finishes.
    pub fn value(self) -> u64 {
        self.value
    }
}

/// Owns submission to one queue. Each submission signals the next value of
/// the timeline semaphore, and its command lists, with every resource they
/// recorded, stay alive until [`Self::maintain`] sees that value reached.
pub struct QueueTimeline {
    id: TimelineId,
    role: QueueRole,
    semaphore: vk::Semaphore,
    state: Mutex<State>,
    /// Signaled when [`State::releasing`] falls.
    released: Condvar,
    pub(super) labels: LabelDepth,
    device: Arc<DeviceShared>,
}

struct State {
    last_submitted: u64,
    /// In submission order, so in value order.
    pending: VecDeque<Pending>,
    /// Submissions taken from `pending` whose resources are still being
    /// dropped, outside the lock.
    releasing: usize,
}

struct Pending {
    value: u64,
    _lists: Vec<CommandList>,
    /// What a queue operation other than a submission keeps alive.
    _retained: Vec<Arc<dyn Any + Send + Sync>>,
}

impl QueueTimeline {
    /// Takes ownership of submission to the queue serving `role`.
    pub fn new(device: &Arc<DeviceShared>, role: QueueRole) -> Result<Arc<Self>, VulkanError> {
        let queue = device
            .queue(role)
            .ok_or(CommandError::NoQueueForRole(role))?;
        if !queue.claim() {
            return Err(CommandError::TimelineTaken.into());
        }
        let semaphore = match create_timeline(device) {
            Ok(semaphore) => semaphore,
            Err(error) => {
                queue.release();
                return Err(error);
            }
        };
        let timeline = Arc::new(Self {
            id: TimelineId::next(),
            role,
            semaphore,
            labels: LabelDepth::default(),
            state: Mutex::new(State {
                last_submitted: 0,
                pending: VecDeque::new(),
                releasing: 0,
            }),
            released: Condvar::new(),
            device: device.clone(),
        });
        device.register_timeline(&timeline);
        Ok(timeline)
    }

    /// The device this timeline submits to.
    pub fn device(&self) -> &Arc<DeviceShared> {
        &self.device
    }

    /// The queue this timeline submits to.
    pub fn queue(&self) -> &Queue {
        self.device
            .queue(self.role)
            .expect("the queue was found when the timeline was made")
    }

    /// The timeline semaphore, for waits on other queues or the host. Only
    /// the timeline may signal it.
    pub fn semaphore(&self) -> vk::Semaphore {
        self.semaphore
    }

    /// Names this timeline in the lists and submissions made for it.
    pub(super) fn id(&self) -> TimelineId {
        self.id
    }

    /// The highest value the GPU has signaled.
    pub fn completed(&self) -> Result<u64, VulkanError> {
        // SAFETY: the semaphore is a live timeline semaphore of this device.
        unsafe {
            self.device
                .raw()
                .get_semaphore_counter_value(self.semaphore)
        }
        .during("vkGetSemaphoreCounterValue")
        .map_err(|error| self.noted(error))
    }

    /// Whether `submission`, from this timeline, has finished.
    pub fn is_complete(&self, submission: Submission) -> Result<bool, VulkanError> {
        self.check(submission)?;
        Ok(self.completed()? >= submission.value)
    }

    /// Submits `lists` in order, waiting on `waits` and signaling `signals`
    /// and the next timeline value. Structs chained to the waits and signals
    /// are left out: Vulkan takes none. Refused with
    /// [`MemoryError::AlreadyMapped`] while the host has a buffer the lists
    /// use mapped.
    ///
    /// # Safety
    /// The semaphores must be valid to wait on and signal: each binary wait
    /// must have a signal submitted before it, and no binary semaphore may be
    /// signaled twice without a wait between. The lists' commands must be
    /// synchronized with work on other queues by these semaphores.
    ///
    /// No other [`QueueTimeline`]'s semaphore may be signaled: only that
    /// timeline signals it, and frees resources by its value. This one's is
    /// refused.
    ///
    /// Until the returned submission finishes, every semaphore in `waits`
    /// and `signals` must stay alive, and nothing may be imported into it.
    /// The timeline keeps the lists alive, but not the semaphores.
    pub unsafe fn submit(
        self: &Arc<Self>,
        mut lists: Vec<CommandList>,
        waits: &[vk::SemaphoreSubmitInfo<'_>],
        signals: &[vk::SemaphoreSubmitInfo<'_>],
    ) -> Result<Submission, VulkanError> {
        if lists.iter().any(|list| list.timeline() != self.id) {
            return Err(CommandError::WrongTimeline.into());
        }
        if lists.iter().any(|list| list.kind != ListKind::Primary) {
            return Err(CommandError::WrongLevel.into());
        }
        self.check_signals(signals)?;
        let mut state = self.lock_state();
        let value = state.last_submitted + 1;
        let submission = Submission {
            timeline: self.id,
            value,
        };
        self.claim_buffers(&mut lists, submission)?;
        let waits: Vec<_> = waits.iter().map(unchained).collect();
        let mut signals: Vec<_> = signals.iter().map(unchained).collect();
        signals.push(
            vk::SemaphoreSubmitInfo::default()
                .semaphore(self.semaphore)
                .value(value)
                .stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS),
        );
        let buffers: Vec<_> = lists
            .iter()
            .map(|list| vk::CommandBufferSubmitInfo::default().command_buffer(list.raw()))
            .collect();
        let info = vk::SubmitInfo2::default()
            .wait_semaphore_infos(&waits)
            .command_buffer_infos(&buffers)
            .signal_semaphore_infos(&signals);
        let submitted = {
            let queue = self.queue().lock();
            // SAFETY: the lists were recorded from pools of this queue's
            // family and are executable; the caller vouches for the
            // semaphores; the queue's lock is held.
            unsafe {
                self.device
                    .raw()
                    .queue_submit2(*queue, &[info], vk::Fence::null())
            }
            .during("vkQueueSubmit2")
        };
        // `noted` locks the queue again, so the lock must be gone by now.
        submitted.map_err(|error| {
            release_claims(&lists, submission);
            self.noted(error)
        })?;
        state.last_submitted = value;
        for list in &lists {
            list.mark_in_flight(self, submission);
        }
        state.pending.push_back(Pending {
            value,
            _lists: lists,
            _retained: Vec::new(),
        });
        Ok(submission)
    }

    /// Refuses this timeline's own semaphore among a caller's `signals`: its
    /// value says which submissions have finished.
    pub(crate) fn check_signals(
        &self,
        signals: &[vk::SemaphoreSubmitInfo<'_>],
    ) -> Result<(), CommandError> {
        if signals.iter().any(|info| info.semaphore == self.semaphore) {
            return Err(CommandError::Invalid(
                "only a timeline itself signals its semaphore",
            ));
        }
        Ok(())
    }

    /// Claims every buffer `lists` use for `submission`, or none of them.
    fn claim_buffers(
        self: &Arc<Self>,
        lists: &mut [CommandList],
        submission: Submission,
    ) -> Result<(), MemoryError> {
        let claimed = lists
            .iter_mut()
            .try_for_each(|list| list.claim_buffers(self, submission));
        if claimed.is_err() {
            release_claims(lists, submission);
        }
        claimed
    }

    /// Runs a queue operation other than a submission, such as a sparse
    /// bind. `operation` gets the locked queue and the submission it must
    /// signal; on success the timeline keeps `retained` until that
    /// submission finishes.
    pub(crate) fn submit_operation(
        &self,
        retained: Vec<Arc<dyn Any + Send + Sync>>,
        operation: impl FnOnce(vk::Queue, Submission) -> Result<(), VulkanError>,
    ) -> Result<Submission, VulkanError> {
        let mut state = self.lock_state();
        let submission = Submission {
            timeline: self.id,
            value: state.last_submitted + 1,
        };
        let done = {
            let queue = self.queue().lock();
            operation(*queue, submission)
        };
        // `noted` locks the queue again, so the lock must be gone by now.
        done.map_err(|error| self.noted(error))?;
        state.last_submitted = submission.value;
        state.pending.push_back(Pending {
            value: submission.value,
            _lists: Vec::new(),
            _retained: retained,
        });
        Ok(submission)
    }

    /// Waits up to `timeout` for `submission`; `false` on timeout.
    pub fn wait(&self, submission: Submission, timeout: Duration) -> Result<bool, VulkanError> {
        self.check(submission)?;
        self.wait_value(submission.value, timeout)
    }

    /// The oldest submission not yet released by [`Self::maintain`].
    pub fn oldest_pending(&self) -> Option<Submission> {
        let state = self.lock_state();
        let value = state.pending.front()?.value;
        Some(Submission {
            timeline: self.id,
            value,
        })
    }

    /// Releases the command lists and resources of finished submissions, at
    /// most `budget` of them. Returns how many were released.
    pub fn maintain(&self, budget: usize) -> usize {
        let completed = match self.completed() {
            Ok(value) => value,
            Err(error) => {
                error!("cannot read the queue timeline: {error}");
                return 0;
            }
        };
        let mut finished = Vec::new();
        {
            let mut state = self.lock_state();
            while finished.len() < budget
                && state
                    .pending
                    .front()
                    .is_some_and(|pending| pending.value <= completed)
            {
                finished.extend(state.pending.pop_front());
            }
            state.releasing += finished.len();
        }
        let count = finished.len();
        // Dropped outside the lock: freeing memory takes the allocator's.
        drop(finished);
        self.lock_state().releasing -= count;
        self.released.notify_all();
        count
    }

    /// Whether any submission still holds its resources, one that
    /// [`Self::maintain`] is releasing on another thread included.
    pub(crate) fn holds_resources(&self) -> bool {
        let state = self.lock_state();
        state.releasing > 0 || !state.pending.is_empty()
    }

    /// Waits until `deadline`, or without limit if there is none, for the
    /// oldest submission to finish, and for its resources to be released
    /// here or on another thread.
    pub(crate) fn release_oldest(&self, deadline: Option<Instant>) -> Result<(), VulkanError> {
        let remaining = || {
            deadline.map_or(Duration::MAX, |deadline| {
                deadline.saturating_duration_since(Instant::now())
            })
        };
        if let Some(oldest) = self.oldest_pending() {
            if !self.wait(oldest, remaining())? {
                return Ok(());
            }
            self.maintain(usize::MAX);
        }
        self.wait_for_releases(remaining());
        Ok(())
    }

    /// Waits up to `timeout` for every [`Self::maintain`] under way to
    /// finish dropping what it took. Whether that timed out isn't reported.
    pub(crate) fn wait_for_releases(&self, timeout: Duration) {
        let state = self.lock_state();
        drop(
            self.released
                .wait_timeout_while(state, timeout, |state| state.releasing > 0)
                .unwrap_or_else(PoisonError::into_inner),
        );
    }

    fn wait_value(&self, value: u64, timeout: Duration) -> Result<bool, VulkanError> {
        let semaphores = [self.semaphore];
        let values = [value];
        let info = vk::SemaphoreWaitInfo::default()
            .semaphores(&semaphores)
            .values(&values);
        let nanos = u64::try_from(timeout.as_nanos()).unwrap_or(u64::MAX);
        // SAFETY: the semaphore is a live timeline semaphore of this device.
        match unsafe { self.device.raw().wait_semaphores(&info, nanos) } {
            Ok(()) => Ok(true),
            Err(vk::Result::TIMEOUT) => Ok(false),
            Err(result) => Err(self.noted(VulkanError::Call {
                call: "vkWaitSemaphores",
                result,
            })),
        }
    }

    /// Passes `error` through the device, logging this queue's checkpoints
    /// once the device is lost.
    fn noted(&self, error: VulkanError) -> VulkanError {
        let error = self.device.note_error(error);
        if is_device_lost(&error) {
            match queue_checkpoints(self) {
                Ok(points) => error!("{:?}: checkpoints reached: {points:?}", self.queue().slot()),
                Err(reason) => debug!("{:?}: no checkpoints: {reason}", self.queue().slot()),
            }
        }
        error
    }

    fn check(&self, submission: Submission) -> Result<(), VulkanError> {
        if submission.timeline == self.id {
            Ok(())
        } else {
            Err(CommandError::WrongTimeline.into())
        }
    }

    fn lock_state(&self) -> MutexGuard<'_, State> {
        // The state changes only by whole pushes and pops, so a poisoned lock
        // still holds a consistent queue of submissions.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl core::fmt::Debug for QueueTimeline {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("QueueTimeline")
            .field("role", &self.role)
            .field("semaphore", &self.semaphore)
            .finish_non_exhaustive()
    }
}

/// `info` without anything chained to it.
fn unchained(info: &vk::SemaphoreSubmitInfo<'_>) -> vk::SemaphoreSubmitInfo<'static> {
    vk::SemaphoreSubmitInfo::default()
        .semaphore(info.semaphore)
        .value(info.value)
        .stage_mask(info.stage_mask)
        .device_index(info.device_index)
}

/// Takes back what `lists` claimed for `submission`, which wasn't made.
fn release_claims(lists: &[CommandList], submission: Submission) {
    for list in lists {
        list.release_claims(submission);
    }
}

impl Drop for QueueTimeline {
    fn drop(&mut self) {
        let last = self.lock_state().last_submitted;
        let finished = self.wait_value(last, DROP_WAIT).unwrap_or_else(|error| {
            error!("waiting for the queue timeline: {error}");
            false
        });
        if !finished {
            error!("the queue timeline didn't finish within {DROP_WAIT:?}; waiting for the device");
            if let Err(error) = self.device.wait_idle() {
                error!("before queue timeline destruction: {error}");
            }
        }
        self.lock_state().pending.clear();
        // SAFETY: no submission still signals the semaphore.
        unsafe { self.device.raw().destroy_semaphore(self.semaphore, None) };
        self.queue().release();
    }
}

fn create_timeline(device: &DeviceShared) -> Result<vk::Semaphore, VulkanError> {
    let mut kind = vk::SemaphoreTypeCreateInfo::default()
        .semaphore_type(vk::SemaphoreType::TIMELINE)
        .initial_value(0);
    let info = vk::SemaphoreCreateInfo::default().push_next(&mut kind);
    // SAFETY: the baseline features enable timeline semaphores.
    unsafe { device.raw().create_semaphore(&info, None) }.during("vkCreateSemaphore (timeline)")
}

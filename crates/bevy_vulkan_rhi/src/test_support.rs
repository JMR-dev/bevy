//! Shared setup for device tests: a headless device per test, capped in number,
//! with validation errors checked at the end.

use alloc::sync::Arc;
use core::ffi::CStr;
use core::time::Duration;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};

use ash::vk;

use crate::capabilities::query::DeviceSupport;
use crate::capabilities::resolver::ResolveError;
use crate::device::DeviceShared;
use crate::device_request::DeviceRequest;
use crate::error::VulkanError;
use crate::instance::{InstanceOptions, InstanceShared};
use crate::surface::WindowSurface;
use crate::swapchain::SwapchainError;
use crate::validation::{ValidationExtras, ValidationLog, VALIDATION_EXTRA_ENV};

/// Set to `1` to make a missing Vulkan device fail device tests instead of skipping them.
const DEVICE_TESTS_ENV: &str = "BEVY_VULKAN_DEVICE_TESTS";

/// Devices open at once across parallel tests. Each one reserves driver threads and
/// memory blocks, which a laptop GPU or lavapipe runs short of quickly.
const MAX_CONCURRENT_DEVICES: usize = 2;

/// How long a test waits for a device slot before failing.
const SLOT_TIMEOUT: Duration = Duration::from_secs(300);

static DEVICE_SLOTS: SlotPool = SlotPool::new(MAX_CONCURRENT_DEVICES);

/// A counting semaphore with a bounded wait.
pub(crate) struct SlotPool {
    capacity: usize,
    in_use: Mutex<usize>,
    freed: Condvar,
}

/// One slot of a [`SlotPool`], returned when dropped.
pub(crate) struct Slot<'pool> {
    pool: &'pool SlotPool,
}

/// Checks that `query`, on another thread, succeeds, but only once `guard`
/// drops.
pub(crate) fn assert_waits_for<G>(guard: G, query: impl FnOnce() -> bool + Send) {
    let (answer, answered) = mpsc::channel();
    std::thread::scope(|scope| {
        scope.spawn(move || answer.send(query()).unwrap());
        let early = answered.recv_timeout(Duration::from_millis(500));
        drop(guard);
        assert_eq!(early, Err(RecvTimeoutError::Timeout));
        assert_eq!(answered.recv_timeout(Duration::from_secs(10)), Ok(true));
    });
}

/// No slot came free within the timeout.
#[derive(Debug)]
pub(crate) struct SlotTimeout;

impl SlotPool {
    pub(crate) const fn new(capacity: usize) -> Self {
        Self {
            capacity,
            in_use: Mutex::new(0),
            freed: Condvar::new(),
        }
    }

    /// Waits up to `timeout` for a free slot.
    pub(crate) fn acquire(&self, timeout: Duration) -> Result<Slot<'_>, SlotTimeout> {
        let in_use = self.lock();
        let (mut in_use, wait) = self
            .freed
            .wait_timeout_while(in_use, timeout, |in_use| *in_use >= self.capacity)
            .unwrap_or_else(PoisonError::into_inner);
        if wait.timed_out() && *in_use >= self.capacity {
            return Err(SlotTimeout);
        }
        *in_use += 1;
        Ok(Slot { pool: self })
    }

    fn lock(&self) -> MutexGuard<'_, usize> {
        // A test that panicked while holding the lock left the count consistent.
        self.in_use.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Drop for Slot<'_> {
    fn drop(&mut self) {
        *self.pool.lock() -= 1;
        self.pool.freed.notify_one();
    }
}

fn device_tests_required(value: Option<&str>) -> bool {
    value == Some("1")
}

/// A headless instance and device for one test.
pub(crate) struct TestDevice {
    pub(crate) device: Arc<DeviceShared>,
    instance: Arc<InstanceShared>,
    log: Arc<ValidationLog>,
    expected_errors: u32,
    name: &'static str,
    _slot: Slot<'static>,
}

/// Opens a headless device for `test_name`, or prints a `SKIP:` line and returns
/// `None` when there is no usable Vulkan device (unless [`DEVICE_TESTS_ENV`] is `1`).
pub(crate) fn test_device(test_name: &'static str) -> Option<TestDevice> {
    test_device_with(test_name, &DeviceRequest::default())
}

/// Two devices for `test_name`, as from [`test_device`]. Pairs open one at
/// a time: tests each holding one slot and waiting for a second would
/// block each other.
pub(crate) fn test_device_pair(test_name: &'static str) -> Option<(TestDevice, TestDevice)> {
    static OPENING: Mutex<()> = Mutex::new(());
    let _opening = OPENING.lock().unwrap_or_else(PoisonError::into_inner);
    Some((test_device(test_name)?, test_device(test_name)?))
}

/// Like [`test_device`], for a device that meets `request`.
pub(crate) fn test_device_with(
    test_name: &'static str,
    request: &DeviceRequest,
) -> Option<TestDevice> {
    test_device_on(test_name, &[], request)
}

/// Like [`test_device_with`], on an instance that also enables
/// `instance_extensions`; skips when the loader doesn't offer one.
pub(crate) fn test_device_on(
    test_name: &'static str,
    instance_extensions: &[&'static CStr],
    request: &DeviceRequest,
) -> Option<TestDevice> {
    let slot = DEVICE_SLOTS
        .acquire(SLOT_TIMEOUT)
        .unwrap_or_else(|_| panic!("{test_name}: no device slot within {SLOT_TIMEOUT:?}"));
    let log = Arc::new(ValidationLog::default());
    let opened = InstanceShared::new(InstanceOptions {
        display: None,
        validation_log: log.clone(),
        validation_extras: extras_from_env(),
        extensions: instance_extensions.to_vec(),
    })
    .and_then(|instance| Ok((DeviceShared::new(&instance, request, None)?, instance)));
    if let Err(VulkanError::InstanceExtensions(ResolveError::Unavailable(name))) = &opened {
        skip(test_name, &format_args!("no {}", name.to_string_lossy()));
        return None;
    }
    match opened {
        Ok((device, instance)) => Some(TestDevice {
            device,
            instance,
            log,
            expected_errors: 0,
            name: test_name,
            _slot: slot,
        }),
        Err(error) => {
            let required = std::env::var(DEVICE_TESTS_ENV).ok();
            assert!(
                !device_tests_required(required.as_deref()),
                "{test_name}: no Vulkan device: {error}"
            );
            skip(test_name, &error);
            None
        }
    }
}

/// Like [`test_device_with`], but skips the test when the device doesn't
/// offer every extension and feature `request` names.
pub(crate) fn test_device_offering(
    test_name: &'static str,
    request: &DeviceRequest,
) -> Option<TestDevice> {
    let support = support_for(test_name, &request.extensions, &[])?;
    if let Some(missing) = request.features.missing_from(&support.features).first() {
        skip(test_name, &format_args!("no {}", missing.member));
        return None;
    }
    test_device_with(test_name, request)
}

/// Whether the default test device offers `extension`, or `None` when there
/// is no device.
pub(crate) fn offers(test_name: &'static str, extension: &CStr) -> Option<bool> {
    let support = probe_support(test_name)?;
    Some(support.extension_names().contains(&extension))
}

/// What the default test device offers, or `None` with a skip line unless
/// it offers every extension and feature named.
pub(crate) fn support_for(
    test_name: &'static str,
    extensions: &[&CStr],
    features: &[&str],
) -> Option<DeviceSupport> {
    let support = probe_support(test_name)?;
    let offered = support.extension_names();
    if let Some(missing) = extensions.iter().find(|name| !offered.contains(name)) {
        skip(test_name, &format_args!("no {}", missing.to_string_lossy()));
        return None;
    }
    if let Some(missing) = features.iter().find(|name| !support.features.is_on(name)) {
        skip(test_name, &format_args!("no {missing}"));
        return None;
    }
    Some(support)
}

/// What the default test device offers, or `None` when there is no device.
pub(crate) fn probe_support(test_name: &'static str) -> Option<DeviceSupport> {
    let probe = test_device(test_name)?;
    let support = probe.device.support().clone();
    probe.finish();
    Some(support)
}

/// Prints a machine-readable line saying `test_name` didn't run, and why.
#[expect(
    clippy::print_stdout,
    reason = "the device-test run script reads SKIP lines from test output"
)]
pub(crate) fn skip(test_name: &str, reason: &dyn core::fmt::Display) {
    println!("SKIP: {test_name}: {reason}");
}

/// A surface without a window, or `None` after a skip line when no driver
/// offers them. Any other failure fails the test.
pub(crate) fn windowless_surface(
    test_name: &str,
    instance: &Arc<InstanceShared>,
) -> Option<WindowSurface> {
    match WindowSurface::headless(instance) {
        Ok(surface) => Some(surface),
        Err(VulkanError::Swapchain(SwapchainError::NeedsExtension(extension))) => {
            skip(test_name, &format_args!("no {extension}"));
            None
        }
        Err(error) => panic!("{test_name}: {error}"),
    }
}

/// A surface from an instance no test device uses, or `None` after a skip
/// line.
pub(crate) fn another_instances_surface(test_name: &str) -> Option<WindowSurface> {
    let other = InstanceShared::new(InstanceOptions::default()).unwrap();
    windowless_surface(test_name, &other)
}

/// A surface without a window that `test`'s device presents to, or `None`
/// after a skip line when its driver can't. The loader offers headless
/// surfaces when any driver does, so this one may not. Any other failure
/// fails the test.
pub(crate) fn headless_surface(test: &TestDevice) -> Option<WindowSurface> {
    let surface = windowless_surface(test.name, &test.device.instance)?;
    match test.device.ensure_can_present_to(&surface) {
        Ok(()) => Some(surface),
        Err(error) if cannot_present(&error) => {
            skip(test.name, &error);
            None
        }
        Err(error) => panic!("{}: {error}", test.name),
    }
}

/// Whether `error`, from asking if a device presents to a surface, says it
/// can't, rather than that the question failed.
pub(crate) fn cannot_present(error: &VulkanError) -> bool {
    matches!(
        error,
        VulkanError::Call {
            call,
            result: vk::Result::ERROR_INCOMPATIBLE_DISPLAY_KHR,
        } if call.starts_with("vkGetPhysicalDeviceSurfaceSupportKHR")
    )
}

/// Prints a skip line and returns `true` when GPU-assisted validation is
/// on, for tests whose work the layer can't instrument; `reason` says why.
pub(crate) fn skip_under_gpu_assisted(test_name: &str, reason: &str) -> bool {
    let on = extras_from_env().gpu_assisted;
    if on {
        skip(test_name, &format_args!("GPU-assisted validation {reason}"));
    }
    on
}

fn extras_from_env() -> ValidationExtras {
    let value = std::env::var(VALIDATION_EXTRA_ENV).unwrap_or_default();
    ValidationExtras::parse(&value).unwrap_or_else(|error| panic!("{error}"))
}

/// Whether all `count` errors were `expected`, and there was one. The log
/// keeps only the last IDs, `reported`, so any it dropped count against it.
fn only_reported(expected: &str, reported: &[String], count: u32) -> bool {
    count > 0 && reported.len() == count as usize && reported.iter().all(|id| id == expected)
}

impl TestDevice {
    /// Whether the validation layer is checking this test's calls.
    pub(crate) fn validation_enabled(&self) -> bool {
        self.instance.validation_enabled()
    }

    /// Another device on this test's instance. Drop it, and everything
    /// made on it, before [`Self::finish`].
    pub(crate) fn another_device(&self) -> Arc<DeviceShared> {
        self.another_device_with(&DeviceRequest::default())
    }

    /// The same, for a device that meets `request`.
    pub(crate) fn another_device_with(&self, request: &DeviceRequest) -> Arc<DeviceShared> {
        DeviceShared::new(&self.instance, request, None).unwrap()
    }

    /// Asserts the validation layer reported `message_id`, and no other
    /// error, since the last check, and counts those errors as expected.
    pub(crate) fn expect_validation_error(&mut self, message_id: &str) {
        let count = self.log.error_count();
        let reported = self.log.take_recent_error_ids();
        assert!(
            only_reported(message_id, &reported, count - self.expected_errors),
            "{}: expected only {message_id}, got {} errors, the last being {reported:?}",
            self.name,
            count - self.expected_errors,
        );
        self.expected_errors = count;
    }

    /// Destroys the device and instance, then fails on unexpected validation errors.
    pub(crate) fn finish(self) {
        let Self {
            device,
            instance,
            log,
            expected_errors,
            name,
            _slot,
        } = self;
        drop(device);
        drop(instance);
        assert_eq!(
            log.error_count(),
            expected_errors,
            "{name}: unexpected validation errors {:?}",
            log.recent_error_ids()
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hands_out_slots_up_to_capacity() {
        let pool = SlotPool::new(2);
        let first = pool.acquire(Duration::ZERO);
        let second = pool.acquire(Duration::ZERO);
        assert!(first.is_ok() && second.is_ok());
        assert!(pool.acquire(Duration::from_millis(10)).is_err());
    }

    #[test]
    fn a_dropped_slot_frees_capacity() {
        let pool = SlotPool::new(1);
        let slot = pool.acquire(Duration::ZERO).unwrap();
        drop(slot);
        assert!(pool.acquire(Duration::ZERO).is_ok());
    }

    #[test]
    fn an_expected_error_hides_no_other() {
        let ids = |ids: &[&str]| ids.iter().map(ToString::to_string).collect::<Vec<_>>();
        assert!(only_reported("A", &ids(&["A"]), 1));
        assert!(only_reported("A", &ids(&["A", "A"]), 2));
        assert!(!only_reported("A", &[], 0), "nothing was reported");
        assert!(!only_reported("A", &ids(&["A", "B"]), 2));
        assert!(!only_reported("A", &ids(&["A"]), 2), "an ID was dropped");
    }

    #[test]
    fn only_a_driver_that_cannot_present_is_skipped() {
        let failed = |call, result| VulkanError::Call { call, result };
        let support = "vkGetPhysicalDeviceSurfaceSupportKHR";
        let incompatible = vk::Result::ERROR_INCOMPATIBLE_DISPLAY_KHR;
        assert!(cannot_present(&failed(support, incompatible)));
        for error in [
            failed(support, vk::Result::ERROR_OUT_OF_HOST_MEMORY),
            failed("vkCreateHeadlessSurfaceEXT", incompatible),
            SwapchainError::Invalid("the surface is from another instance").into(),
        ] {
            assert!(!cannot_present(&error), "{error}");
        }
    }

    #[test]
    fn device_tests_are_required_only_when_the_variable_is_1() {
        assert!(device_tests_required(Some("1")));
        assert!(!device_tests_required(Some("0")));
        assert!(!device_tests_required(None));
    }
}

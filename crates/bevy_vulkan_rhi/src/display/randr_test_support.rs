//! Opens the X server named by `DISPLAY` and lists its `RandR` outputs and
//! providers, for the Xlib display lookup test.

use core::ffi::c_void;
use core::ptr::NonNull;

use ash::vk;
use x11_dl::xlib::{Display, Xlib};
use x11_dl::xrandr::Xrandr;

/// What the X server reports through `RandR`.
pub(crate) struct RandrScreen {
    /// An open Xlib connection, closed after the closure returns.
    pub(crate) connection: NonNull<c_void>,
    pub(crate) outputs: Vec<vk::RROutput>,
    /// The GPUs driving the server; none under Xwayland, whose outputs
    /// stand for the compositor's and map to no GPU connector.
    pub(crate) providers: usize,
}

/// Runs `with` on the X server's screen, closing the connection afterward.
/// `Err` says why there is no server to ask, for a skip line.
pub(crate) fn with_randr_screen<R>(with: impl FnOnce(&RandrScreen) -> R) -> Result<R, String> {
    if std::env::var_os("DISPLAY").is_none() {
        return Err("DISPLAY is unset".into());
    }
    let xlib = Xlib::open().map_err(|error| format!("Xlib: {error}"))?;
    let xrandr = Xrandr::open().map_err(|error| format!("Xrandr: {error}"))?;
    // SAFETY: a null name opens the server `DISPLAY` names.
    let connection = unsafe { (xlib.XOpenDisplay)(core::ptr::null()) };
    let Some(connection) = NonNull::new(connection) else {
        return Err("XOpenDisplay failed".into());
    };
    let outcome = describe(&xlib, &xrandr, connection).map(|screen| with(&screen));
    // SAFETY: the connection is open, and nothing uses it after this.
    unsafe { (xlib.XCloseDisplay)(connection.as_ptr()) };
    outcome
}

fn describe(
    xlib: &Xlib,
    xrandr: &Xrandr,
    connection: NonNull<Display>,
) -> Result<RandrScreen, String> {
    let dpy = connection.as_ptr();
    // SAFETY: `dpy` is an open connection.
    let root = unsafe { (xlib.XDefaultRootWindow)(dpy) };
    // SAFETY: as above.
    let resources = unsafe { (xrandr.XRRGetScreenResourcesCurrent)(dpy, root) };
    let resources =
        NonNull::new(resources).ok_or("XRRGetScreenResourcesCurrent failed".to_owned())?;
    // SAFETY: Xrandr filled the resources; `outputs` holds `noutput`
    // entries until they are freed, once, right after.
    let outputs = unsafe {
        let listed = resources.as_ref();
        let count = usize::try_from(listed.noutput).unwrap_or(0);
        let outputs = core::slice::from_raw_parts(listed.outputs, count).to_vec();
        (xrandr.XRRFreeScreenResources)(resources.as_ptr());
        outputs
    };
    // SAFETY: `dpy` is an open connection.
    let providers = unsafe { (xrandr.XRRGetProviderResources)(dpy, root) };
    let providers = NonNull::new(providers).ok_or("XRRGetProviderResources failed".to_owned())?;
    // SAFETY: Xrandr filled the resources, which are freed once, right after.
    let providers = unsafe {
        let count = usize::try_from(providers.as_ref().nproviders).unwrap_or(0);
        (xrandr.XRRFreeProviderResources)(providers.as_ptr());
        count
    };
    Ok(RandrScreen {
        connection: connection.cast(),
        outputs,
        providers,
    })
}

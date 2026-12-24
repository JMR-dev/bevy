//! What the Vulkan registry says about each extension, as constants.

use core::ffi::CStr;

/// Whether an extension is enabled on the instance or on a device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExtensionKind {
    /// Enabled in `VkInstanceCreateInfo`.
    Instance,
    /// Enabled in `VkDeviceCreateInfo`.
    Device,
}

/// A registry `depends` expression.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Depends {
    /// Another extension must be enabled.
    Extension(&'static CStr),
    /// The API version must be at least this (a `vk::API_VERSION_*` value).
    Version(u32),
    /// Every operand must hold.
    All(&'static [Depends]),
    /// At least one operand must hold.
    Any(&'static [Depends]),
}

/// What an extension was promoted to, or deprecated or obsoleted by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Replacement {
    /// A core API version (a `vk::API_VERSION_*` value).
    Core(u32),
    /// Another extension.
    Extension(&'static CStr),
    /// An extension that isn't part of Vulkan (for example Vulkan SC only).
    Unsupported(&'static CStr),
    /// Deprecated with no replacement.
    Nothing,
}

/// The window system or OS an extension belongs to, when it isn't portable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Platform {
    /// Android.
    Android,
    /// The `DirectFB` window system.
    DirectFb,
    /// Fuchsia.
    Fuchsia,
    /// Google Games Platform.
    Ggp,
    /// iOS through `MoltenVK`.
    Ios,
    /// macOS through `MoltenVK`.
    MacOs,
    /// Metal interop.
    Metal,
    /// Provisional (beta) extensions.
    Provisional,
    /// QNX Screen.
    Screen,
    /// Nintendo Vi.
    Vi,
    /// Wayland.
    Wayland,
    /// Windows.
    Win32,
    /// X11 through XCB.
    Xcb,
    /// X11 through Xlib.
    Xlib,
    /// The X11 `RandR` extension through Xlib.
    XlibXrandr,
}

/// One extension's registry entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExtensionInfo {
    /// The extension name, from ash.
    pub name: &'static CStr,
    /// The specification version ash was generated from.
    pub spec_version: u32,
    /// Instance or device extension.
    pub kind: ExtensionKind,
    /// What must be enabled, or which API version is needed, to enable it.
    pub depends: Option<Depends>,
    /// The core version or extension it was promoted to.
    pub promoted_to: Option<Replacement>,
    /// What deprecated it.
    pub deprecated_by: Option<Replacement>,
    /// What obsoleted it.
    pub obsoleted_by: Option<Replacement>,
    /// The platform it needs, if any.
    pub platform: Option<Platform>,
    /// Whether it is a provisional (beta) extension.
    pub provisional: bool,
}

impl ExtensionInfo {
    const fn new(name: &'static CStr, spec_version: u32, kind: ExtensionKind) -> Self {
        Self {
            name,
            spec_version,
            kind,
            depends: None,
            promoted_to: None,
            deprecated_by: None,
            obsoleted_by: None,
            platform: None,
            provisional: false,
        }
    }

    /// An instance extension.
    pub const fn instance(name: &'static CStr, spec_version: u32) -> Self {
        Self::new(name, spec_version, ExtensionKind::Instance)
    }

    /// A device extension.
    pub const fn device(name: &'static CStr, spec_version: u32) -> Self {
        Self::new(name, spec_version, ExtensionKind::Device)
    }

    /// Sets the `depends` expression.
    pub const fn depends(mut self, depends: Depends) -> Self {
        self.depends = Some(depends);
        self
    }

    /// Sets what it was promoted to.
    pub const fn promoted_to(mut self, replacement: Replacement) -> Self {
        self.promoted_to = Some(replacement);
        self
    }

    /// Sets what deprecated it.
    pub const fn deprecated_by(mut self, replacement: Replacement) -> Self {
        self.deprecated_by = Some(replacement);
        self
    }

    /// Sets what obsoleted it.
    pub const fn obsoleted_by(mut self, replacement: Replacement) -> Self {
        self.obsoleted_by = Some(replacement);
        self
    }

    /// Sets the platform it needs.
    pub const fn platform(mut self, platform: Platform) -> Self {
        self.platform = Some(platform);
        self
    }

    /// Marks it provisional.
    pub const fn provisional(mut self) -> Self {
        self.provisional = true;
        self
    }
}

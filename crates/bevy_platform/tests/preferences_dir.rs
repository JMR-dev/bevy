//! Tests for [`bevy_platform::dirs::preferences_dir`] with platform-specific behavior.

#![cfg(feature = "std")]
#![allow(unsafe_code, reason = "Tests manipulate environment variables.")]

#[cfg(target_os = "linux")]
#[test]
fn preferences_dir_follows_xdg() {
    use bevy_platform::dirs::preferences_dir;
    use std::env;

    // a default path should be returned when XDG_CONFIG_HOME is not set
    // SAFETY: no multi-threaded access to the environment
    // 1. integration tests are a standalone process
    // 2. we have a single #[test], so no parallel execution
    unsafe {
        env::remove_var("BEVY_SETTINGS_DIR");
        env::remove_var("XDG_CONFIG_HOME");
        env::set_var("HOME", "/home/somebody");
    }
    let default = preferences_dir().unwrap();
    assert_eq!(default.to_str(), Some("/home/somebody/.config"));

    // the default path should also be returned when XDG_CONFIG_HOME is set but empty
    // SAFETY: no multi-threaded access to the environment
    unsafe { env::set_var("XDG_CONFIG_HOME", "") }
    assert_eq!(preferences_dir(), Some(default.clone()));

    // when set, the path should be returned if it's absolute
    // SAFETY: no multi-threaded access to the environment
    unsafe { env::set_var("XDG_CONFIG_HOME", "/tmp") }
    assert_eq!(preferences_dir(), Some("/tmp".into()));

    // when set to a relative path, it should be ignored and the default path should be returned
    // SAFETY: no multi-threaded access to the environment
    unsafe { env::set_var("XDG_CONFIG_HOME", "relative/path") }
    assert_eq!(preferences_dir(), Some(default));
}

#[cfg(target_os = "macos")]
#[test]
fn preferences_dir_is_in_the_library() {
    use bevy_platform::dirs::preferences_dir;
    use std::env;

    // SAFETY: This is the only test in the process on macOS.
    unsafe {
        env::remove_var("BEVY_SETTINGS_DIR");
        env::set_var("HOME", "/Users/somebody");
    }
    let expected = "/Users/somebody/Library/Preferences";
    assert_eq!(preferences_dir().unwrap().to_str(), Some(expected));
}

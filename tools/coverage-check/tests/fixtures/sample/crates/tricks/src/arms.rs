//! Conditional macros outside of functions, and without `if`.

cfg_select! {
    windows => {
        pub static NAME: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
            String::from("windows")
        });
    }
    _ => {
        pub static NAME: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
            name().to_owned()
        });

        fn name() -> &'static str {
            #[cfg(target_os = "android")]
            return "android";
            #[cfg(not(target_os = "android"))]
            "other"
        }
    }
}

/// Macros with statements instead of `if`.
pub fn counted() -> u32 {
    let mut count = 1;
    crate::cfg::web! {
        count += 1;
    }
    crate::cfg::std! {
        count += 2;
    }
    count
}

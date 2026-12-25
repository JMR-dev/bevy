//! Conditional code inside expressions. If such an expression has no branch
//! left, a report marks all of its lines, those of removed code too.

/// Where something comes from.
pub enum Source {
    /// Here.
    Local,
    /// Another computer.
    #[cfg(feature = "remote")]
    Remote(u16),
}

fn log(text: &str) -> usize {
    text.len()
}

fn same(value: usize) -> usize {
    value
}

/// Without the feature, one arm is left. No test uses the other.
pub fn port(source: Source) -> u16 {
    match source {
        Source::Local => 0,
        #[cfg(feature = "remote")]
        Source::Remote(port) => {
            log("remote");
            port
        }
    }
}

/// A block as an argument.
pub fn values() -> Vec<usize> {
    let mut values = Vec::new();
    values.push({
        #[cfg(windows)]
        {
            log("windows")
        }
        #[cfg(not(windows))]
        {
            log("other")
        }
    });
    values
}

/// A macro as an argument.
pub fn selected() -> usize {
    same(cfg_select! {
        windows => {
            log("windows")
        }
        _ => {
            log("other")
        }
    })
}

/// A block as an operand.
pub fn added(mut value: usize) -> usize {
    value += {
        #[cfg(windows)]
        log("windows");
        log("any")
    };
    value
}

/// A block with a method called on it.
pub fn squared(value: usize) -> usize {
    {
        #[cfg(windows)]
        log("windows");
        value
    }
    .pow(2)
}

/// Settings with conditional fields.
pub struct Settings {
    /// Always there.
    pub size: usize,
    /// Only with the feature.
    #[cfg(feature = "remote")]
    pub port: usize,
    /// Only on Windows.
    #[cfg(windows)]
    pub shade: usize,
}

/// Fields of a struct.
pub fn settings() -> Settings {
    Settings {
        size: log("size"),
        #[cfg(feature = "remote")]
        port: log("port"),
        #[cfg(windows)]
        shade: log("shade"),
    }
}

/// Elements of an array.
pub fn endings() -> Vec<&'static str> {
    [
        "a",
        #[cfg(windows)]
        "b",
    ]
    .to_vec()
}

/// The report can't tell whether the first call was compiled, and nothing else
/// depends on the same condition.
pub fn unsettled() -> usize {
    same({
        #[cfg(target_pointer_width = "64")]
        log("wide");
        log("any")
    })
}

/// A branch ends the wrapping, so the report is right about what follows.
pub fn branching(short: bool) -> usize {
    same({
        let length = if short { 3 } else { 10 };
        #[cfg(windows)]
        log("windows");
        length
    })
}

/// Compiled, which shows that the feature is off.
#[cfg(not(feature = "remote"))]
pub fn settles() {}

/// Compiled, which shows that the feature is on.
#[cfg(feature = "remote")]
pub fn settles() {
    log("remote");
}

/// Not compiled, which shows that this isn't Windows.
#[cfg(windows)]
pub fn shade() {}

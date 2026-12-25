//! Keeps the log messages of each thread, so that tests can read their own.

use alloc::{string::String, vec::Vec};
use core::cell::RefCell;
use log::{LevelFilter, Log, Metadata, Record};
use std::{sync::Once, thread_local};

thread_local! {
    static MESSAGES: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

struct ThreadLog;

impl Log for ThreadLog {
    fn enabled(&self, _metadata: &Metadata) -> bool {
        true
    }

    fn log(&self, record: &Record) {
        let message = alloc::format!("{}: {}", record.level(), record.args());
        MESSAGES.with_borrow_mut(|messages| messages.push(message));
    }

    fn flush(&self) {}
}

/// Runs the function, and returns what it logged on this thread, with the level in front.
pub(super) fn messages_of(function: impl FnOnce()) -> Vec<String> {
    static INSTALL: Once = Once::new();
    INSTALL.call_once(|| {
        log::set_logger(&ThreadLog).expect("no other test sets a logger");
        log::set_max_level(LevelFilter::Debug);
    });
    MESSAGES.take();
    function();
    MESSAGES.take()
}

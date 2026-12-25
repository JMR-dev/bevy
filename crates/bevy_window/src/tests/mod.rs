//! Tests for the parts of the crate that need no window system.

mod cursor;
mod display_target;
mod events;
mod plugin;
mod raw_handle;
#[cfg(feature = "bevy_reflect")]
mod reflection;
mod window;

extern crate std;

use alloc::{format, string::String, vec::Vec};
use bevy_ecs::{entity::Entity, world::World};
use log::{LevelFilter, Log, Metadata, Record};
use std::{cell::RefCell, sync::Once, thread_local};

thread_local! {
    static MESSAGES: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// Keeps what each thread logs, so that tests don't see each other's messages.
struct Collector;

impl Log for Collector {
    fn enabled(&self, _: &Metadata) -> bool {
        true
    }

    fn log(&self, record: &Record) {
        MESSAGES.with_borrow_mut(|messages| {
            messages.push(format!("{} {}", record.level(), record.args()));
        });
    }

    fn flush(&self) {}
}

/// Runs `code`, and returns what this thread logged meanwhile, as "LEVEL message".
fn logged(code: impl FnOnce()) -> Vec<String> {
    static INSTALL: Once = Once::new();
    INSTALL.call_once(|| {
        log::set_logger(&Collector).unwrap();
        log::set_max_level(LevelFilter::Trace);
    });
    MESSAGES.take();
    code();
    MESSAGES.take()
}

/// Two entities that differ.
fn two_entities() -> [Entity; 2] {
    let mut world = World::new();
    [world.spawn_empty().id(), world.spawn_empty().id()]
}

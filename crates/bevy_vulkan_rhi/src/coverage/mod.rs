//! Checks the crate covers everything ash 0.38 supports: it calls every
//! core and extension command, or [`exempt`] records why not.
//!
//! "Calls" is judged from the crate's own source, by [`source`], so an
//! entry can't claim support that isn't there. An exemption for something
//! the crate does call fails too, so the lists can't go stale.

mod exempt;
pub(crate) mod source;

use alloc::collections::BTreeSet;
use alloc::string::String;
use alloc::vec::Vec;
use core::ffi::CStr;

use self::exempt::{CommandReason, ExtensionReason, COMMANDS, EXTENSIONS};
use self::source::CrateSource;
use crate::capabilities::command_set::{CommandSet, Provider};
use crate::capabilities::extension_info::{ExtensionInfo, Platform, Replacement};
use crate::capabilities::generated::COMMAND_TABLES;
use crate::capabilities::registry::extension;

/// The longest promotion chain in the registry is two extensions and a core
/// version, as for `VK_AMD_draw_indirect_count`.
const MAX_PROMOTIONS: usize = 4;

fn command_sets() -> impl Iterator<Item = &'static CommandSet> {
    COMMAND_TABLES.iter().flat_map(|table| table.iter())
}

/// Every command, whichever version or extension defines it.
fn all_commands() -> BTreeSet<&'static str> {
    command_sets()
        .flat_map(|set| set.commands.iter().copied())
        .collect()
}

fn all_core_commands() -> BTreeSet<&'static str> {
    command_sets()
        .filter(|set| matches!(set.provider, Provider::Core(_)))
        .flat_map(|set| set.commands.iter().copied())
        .collect()
}

/// Whether `info` was promoted, in one step or more, to a core version.
fn reaches_core(info: &ExtensionInfo) -> bool {
    let mut next = info.promoted_to;
    for _ in 0..MAX_PROMOTIONS {
        match next {
            Some(Replacement::Core(_)) => return true,
            Some(Replacement::Extension(name)) => {
                next = extension(name).and_then(|info| info.promoted_to);
            }
            _ => return false,
        }
    }
    panic!("{:?} has a longer promotion chain", info.name);
}

/// Whether `info` belongs to a platform this backend doesn't target.
/// Extensions are detected there, not wrapped.
fn is_foreign_platform(info: &ExtensionInfo) -> bool {
    !matches!(
        info.platform,
        None | Some(
            Platform::Wayland
                | Platform::Xcb
                | Platform::Xlib
                | Platform::XlibXrandr
                | Platform::Provisional
        )
    )
}

fn extension_reason(name: &CStr) -> Option<ExtensionReason> {
    EXTENSIONS
        .iter()
        .find(|(exempt, _)| *exempt == name)
        .map(|(_, reason)| *reason)
}

/// Whether the crate is expected to call commands of `set`: it isn't for
/// extensions of other platforms or exempt as a whole.
fn is_covered(set: &CommandSet) -> bool {
    match set.provider {
        Provider::Core(_) => true,
        Provider::Extension(name) => {
            !is_foreign_platform(extension(name).unwrap()) && extension_reason(name).is_none()
        }
    }
}

/// The commands of `set` the crate doesn't call, by core name for an
/// extension that became core. An extension's command counts as called
/// under its unsuffixed name when the extension became core, or when the
/// crate loads the extension through ash's wrapper, which drops suffixes.
fn uncalled(set: &CommandSet, source: &CrateSource) -> Vec<&'static str> {
    let (is_core, is_loaded) = match set.provider {
        Provider::Core(_) => (false, false),
        Provider::Extension(name) => (reaches_core(extension(name).unwrap()), source.loads(name)),
    };
    let core = all_core_commands();
    let mut missing = Vec::new();
    for &command in set.commands {
        let unsuffixed = command.rsplit_once('_').map_or(command, |(name, _)| name);
        let counts = is_core || is_loaded;
        if source.calls(command) || (counts && source.calls(unsuffixed)) {
            continue;
        }
        let has_core_name = is_core && core.contains(unsuffixed);
        missing.push(if has_core_name { unsuffixed } else { command });
    }
    missing
}

#[test]
fn lists_every_command_ash_binds() {
    let extensions = command_sets()
        .filter(|set| matches!(set.provider, Provider::Extension(_)))
        .count();
    // ash 0.38 has 149 modules with commands; VK_ANDROID_native_buffer is
    // disabled in the registry.
    assert_eq!(extensions, 148);
    assert!(all_commands().contains("cmd_draw"));
    assert!(all_commands().contains("create_mac_os_surface_mvk"));
}

#[test]
fn every_command_is_called_or_exempt() {
    let source = CrateSource::read();
    let exempt: BTreeSet<_> = COMMANDS.iter().map(|(command, _)| *command).collect();
    let mut missing = Vec::new();
    for set in command_sets().filter(|set| is_covered(set)) {
        missing.extend(
            uncalled(set, &source)
                .into_iter()
                .filter(|command| !exempt.contains(command))
                .map(|command| alloc::format!("{:?}: {command}", set.provider)),
        );
    }
    assert!(
        missing.is_empty(),
        "neither called nor exempt:\n{}",
        missing.join("\n")
    );
}

#[test]
fn exempt_extensions_have_commands_and_no_loader() {
    let source = CrateSource::read();
    for &(name, reason) in EXTENSIONS {
        let listed = command_sets().any(|set| set.provider == Provider::Extension(name));
        assert!(listed, "{name:?} has no commands");
        assert!(!source.loads(name), "{name:?} is loaded, not {reason:?}");
        let info = extension(name).unwrap();
        assert!(!is_foreign_platform(info), "{name:?} is exempt by platform");
    }
}

#[test]
fn exempt_commands_are_uncalled_and_their_stand_ins_are_not() {
    let source = CrateSource::read();
    let missing: BTreeSet<_> = command_sets()
        .filter(|set| is_covered(set))
        .flat_map(|set| uncalled(set, &source))
        .collect();
    for (command, reason) in COMMANDS {
        assert!(missing.contains(command), "{command} needs no exemption");
        if let CommandReason::Uses(stand_in) = reason {
            assert!(
                source.calls(stand_in),
                "{command}: {stand_in} is not called"
            );
        }
    }
}

#[test]
fn exemptions_are_listed_once() {
    let extensions: BTreeSet<_> = EXTENSIONS.iter().map(|(name, _)| name).collect();
    assert_eq!(extensions.len(), EXTENSIONS.len());
    let commands: BTreeSet<_> = COMMANDS.iter().map(|(name, _)| name).collect();
    assert_eq!(commands.len(), COMMANDS.len());
}

#[test]
fn source_calls_ignore_comments_and_need_a_receiver() {
    let source = CrateSource::parse(&String::from(
        "// device.cmd_draw(raw)\n\
         fn cmd_dispatch() {}\n\
         (fns.cmd_encode_video_khr)(raw, &info);\n\
         self.device()\n    .cmd_blit_image2(raw, &info);\n\
         let table: ash::khr::swapchain::Device;",
    ));
    assert!(!source.calls("cmd_draw"));
    assert!(!source.calls("cmd_dispatch"));
    assert!(source.calls("cmd_encode_video_khr"));
    assert!(source.calls("cmd_blit_image2"));
    assert!(source.loads(ash::khr::swapchain::NAME));
    assert!(!source.loads(ash::khr::surface::NAME));
}

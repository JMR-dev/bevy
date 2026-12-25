//! Tests every arm of the macros in [`bevy_platform::cfg`], which coverage reports don't show.

use bevy_platform::cfg;

/// `yes` and `no` never depend on how the tests are built: `all()` always holds, `any()` never.
mod aliases {
    use bevy_platform::cfg::define_alias;

    define_alias! {
        #[cfg(all())] => {
            /// Always active.
            yes
        }
        #[cfg(any())] => {
            /// Never active.
            no
        }
    }

    pub mod alone {
        super::define_alias! { #[cfg(all())] => yes }
    }

    pub mod with_comma {
        super::define_alias! { #[cfg(any())] => no, }
    }

    pub mod listed {
        super::define_alias! {
            #[cfg(any())] => no,
            #[cfg(all())] => yes
        }
    }
}

#[test]
fn aliases_evaluate_to_whether_they_are_active() {
    let active = [
        aliases::yes!(),
        aliases::alone::yes!(),
        aliases::listed::yes!(),
        cfg::enabled!(),
    ];
    assert_eq!(active, [true; 4]);
    let inactive = [
        aliases::no!(),
        aliases::with_comma::no!(),
        aliases::listed::no!(),
        cfg::disabled!(),
    ];
    assert_eq!(inactive, [false; 4]);
}

#[test]
fn aliases_keep_or_drop_a_block() {
    let mut kept = vec!["start"];
    aliases::yes! { kept.push("yes"); }
    aliases::no! { kept.push("no"); }
    assert_eq!(kept, ["start", "yes"]);
}

#[test]
fn aliases_choose_between_two_blocks() {
    let chosen = [
        aliases::yes! { if { "first" } else { "second" } },
        aliases::no! { if { "first" } else { "second" } },
    ];
    assert_eq!(chosen, ["first", "second"]);
}

#[test]
fn switch_takes_the_first_active_arm() {
    let first = cfg::switch!({
        aliases::yes => { "first" }
        aliases::yes => { "second" }
        _ => { "rest" }
    });
    let second = cfg::switch!({
        aliases::no => { "first" }
        aliases::yes => { "second" }
        _ => { "rest" }
    });
    let rest = cfg::switch!({
        aliases::no => { "first" }
        aliases::no => { "second" }
        _ => { "rest" }
    });
    assert_eq!([first, second, rest], ["first", "second", "rest"]);
}

#[test]
fn switch_understands_conditions() {
    // `cfg` can only be on statements, so these arms hold functions.
    cfg::switch! {
        #[cfg(any())] => { fn first() -> u8 { 1 } }
        #[cfg(all())] => { fn first() -> u8 { 2 } }
        _ => { fn first() -> u8 { 3 } }
    }
    cfg::switch! {
        #[cfg(any())] => { fn second() -> u8 { 1 } }
        aliases::no => { fn second() -> u8 { 2 } }
        _ => { fn second() -> u8 { 3 } }
    }
    assert_eq!((first(), second()), (2, 3));
}

#[test]
fn switch_without_an_active_arm_is_empty() {
    let mut kept = vec![0];
    cfg::switch! { aliases::no => { kept.push(1); } }
    cfg::switch! { #[cfg(any())] => { kept.push(2); } }
    cfg::switch! { #[cfg(all())] => { kept.push(3); } }
    assert_eq!(kept, [0, 3]);
}

/// The tests are built with the same features as the crate.
#[test]
fn aliases_of_the_crate_match_its_features() {
    let has_atomic_pointers = cfg!(target_has_atomic = "ptr");
    let is_web = cfg!(all(target_family = "wasm", feature = "web"));
    let expected = [
        (cfg::alloc!(), cfg!(feature = "alloc")),
        (cfg::std!(), cfg!(feature = "std")),
        (cfg::panic_unwind!(), cfg!(panic = "unwind")),
        (cfg::panic_abort!(), cfg!(panic = "abort")),
        (cfg::web!(), is_web),
        (cfg::arc!(), cfg!(feature = "alloc") && has_atomic_pointers),
        (cfg::critical_section!(), cfg!(feature = "critical-section")),
    ];
    for (index, (alias, condition)) in expected.into_iter().enumerate() {
        assert_eq!(alias, condition, "alias {index}");
    }
}

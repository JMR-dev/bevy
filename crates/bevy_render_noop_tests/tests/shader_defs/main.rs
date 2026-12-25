//! Checks that Rust and the shaders agree on the names of shader defs.
//!
//! Rust switches parts of a shader on by name, and a shader takes a name that
//! nothing set as "off". So a name that is misspelled on one side, or lost on
//! one side in a merge, gives another shader and no error. This test reads the
//! names of both sides from the source text of all crates and compares them.
//!
//! It compares the two sets of names, not the places. Many names are set in
//! several Rust files or read in several shaders, and such a name still has
//! both sides when one of those places loses it or misspells it. That loss
//! isn't seen here. A list of the places of each name would see it, but it
//! would change with nearly every merge from upstream, so there is none. A
//! scene in `tests/renderer` notices such a loss only if it makes a shader
//! invalid or changes the scene's passes and draws.

extern crate alloc;

mod audit;
mod known;
mod scan;

use std::path::Path;

use audit::audit;
use known::KNOWN;
use scan::DefNames;

/// Folders that are left out, wherever they are: build output, the crate that
/// implements shader defs and tests them with names of its own, and this crate.
const SKIPPED_FOLDERS: &[&str] = &["target", "bevy_shader", "bevy_render_noop_tests"];

#[test]
fn rust_and_the_shaders_agree_on_the_names_of_shader_defs() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("this crate is in the folder of all crates");
    let names = DefNames::below(crates, SKIPPED_FOLDERS);

    let complaints = audit(&names, &KNOWN);

    assert!(
        complaints.is_empty(),
        "\n{}\nIf a name is one-sided on purpose, add it to `known.rs` with the reason. \
        Take a case that no longer applies out of that file.\n",
        complaints.join("\n")
    );
}

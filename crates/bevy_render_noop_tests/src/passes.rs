//! The passes of a frame, compared with the work that a scene should cause.

use alloc::collections::BTreeMap;

/// One pass that `wgpu` encoded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EncodedPass {
    /// The label that the pass was begun with. Empty if it has none.
    pub label: String,
    /// How many commands of the pass draw something or, in a compute pass,
    /// dispatch work. A command that draws many meshes at once counts as one.
    pub draws: usize,
}

/// The work under one label in one frame: the label, how many passes have
/// it, and how many draws all of them make together.
pub type PassWork<'a> = (&'a str, usize, usize);

/// The number of passes and of their draws.
type Work = (usize, usize);

fn work_by_label(passes: &[EncodedPass]) -> BTreeMap<&str, Work> {
    let mut work: BTreeMap<&str, Work> = BTreeMap::new();
    for pass in passes {
        let (count, draws) = work.entry(pass.label.as_str()).or_default();
        *count += 1;
        *draws += pass.draws;
    }
    work
}

/// One line for each label whose work differs from the expected one.
pub(crate) fn complaints(passes: &[EncodedPass], expected: &[PassWork<'_>]) -> Vec<String> {
    let found = work_by_label(passes);
    let mut complaints = Vec::new();
    if passes.is_empty() && !expected.is_empty() {
        complaints.push(
            "wgpu logged no pass at all. If Bevy still renders, wgpu has changed the log \
            lines that `frame_log.rs` reads"
                .to_string(),
        );
    }
    for &(label, count, draws) in expected {
        match found.get(label) {
            None => complaints.push(format!(
                "no pass `{label}`, where {count} with {draws} draws are expected"
            )),
            Some(&work) if work != (count, draws) => complaints.push(format!(
                "`{label}`: {} with {} draws, where {count} with {draws} draws are expected",
                work.0, work.1
            )),
            Some(_) => {}
        }
    }
    let is_expected = |label: &str| expected.iter().any(|&(known, ..)| known == label);
    for (label, (count, draws)) in &found {
        if !is_expected(label) {
            complaints.push(format!(
                "`{label}` isn't expected: {count} with {draws} draws"
            ));
        }
    }
    complaints
}

/// The work of a frame as the lines of a list of [`PassWork`], sorted by label.
pub(crate) fn table(passes: &[EncodedPass]) -> String {
    work_by_label(passes)
        .iter()
        .map(|(label, (count, draws))| format!("    ({label:?}, {count}, {draws}),\n"))
        .collect()
}

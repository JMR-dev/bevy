//! The passes of a frame, compared with the work that a scene should cause.

use alloc::collections::BTreeMap;

/// One pass that `wgpu` encoded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EncodedPass {
    /// The label that the pass was begun with. Empty if it has none.
    pub label: String,
    /// How many commands of the pass draw something or, in a compute pass,
    /// dispatch work. A command that draws many meshes at once counts as one.
    /// A direct draw without vertices or without instances isn't counted, and
    /// neither is a dispatch of no work group.
    pub draws: usize,
    /// How many instances the direct draws of the pass have together.
    ///
    /// An indirect draw takes its counts from a buffer on the GPU. It counts
    /// as a draw and adds nothing here, so whether it draws anything, and how
    /// much, can't be checked.
    pub instances: usize,
}

/// The work under one label in one frame: the label, how many passes have
/// it, how many draws all of them make together, and how many instances the
/// direct draws among those have.
pub type PassWork<'a> = (&'a str, usize, usize, usize);

/// The number of passes, of their draws, and of the instances of their
/// direct draws.
type Work = (usize, usize, usize);

fn work_by_label(passes: &[EncodedPass]) -> BTreeMap<&str, Work> {
    let mut work: BTreeMap<&str, Work> = BTreeMap::new();
    for pass in passes {
        let (count, draws, instances) = work.entry(pass.label.as_str()).or_default();
        *count += 1;
        *draws += pass.draws;
        *instances += pass.instances;
    }
    work
}

fn describe((count, draws, instances): Work) -> String {
    format!("{count} with {draws} draws of {instances} instances")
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
    for &(label, count, draws, instances) in expected {
        let expected_work = (count, draws, instances);
        match found.get(label) {
            None => complaints.push(format!(
                "no pass `{label}`, where {} are expected",
                describe(expected_work)
            )),
            Some(&work) if work != expected_work => complaints.push(format!(
                "`{label}`: {}, where {} are expected",
                describe(work),
                describe(expected_work)
            )),
            Some(_) => {}
        }
    }
    let is_expected = |label: &str| expected.iter().any(|&(known, ..)| known == label);
    for (label, &work) in &found {
        if !is_expected(label) {
            complaints.push(format!("`{label}` isn't expected: {}", describe(work)));
        }
    }
    complaints
}

/// The work of a frame as the lines of a list of [`PassWork`], sorted by label.
pub(crate) fn table(passes: &[EncodedPass]) -> String {
    work_by_label(passes)
        .iter()
        .map(|(label, (count, draws, instances))| {
            format!("    ({label:?}, {count}, {draws}, {instances}),\n")
        })
        .collect()
}

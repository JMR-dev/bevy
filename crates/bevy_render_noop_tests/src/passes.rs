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

/// What to look at first when a frame has none of the passes, or none of the
/// draws, that are expected: `wgpu` may word its log lines in a new way.
fn hint_at_the_wording(passes: &[EncodedPass], expected: &[PassWork<'_>]) -> Option<&'static str> {
    let draws_are_expected = expected.iter().any(|&(_, _, draws, _)| draws > 0);
    let draws_nothing = passes.iter().all(|pass| pass.draws == 0);
    if passes.is_empty() && !expected.is_empty() {
        Some(
            "wgpu logged no pass at all. If Bevy still renders, wgpu has changed the log \
            lines that `frame_log.rs` reads",
        )
    } else if draws_are_expected && draws_nothing {
        Some(
            "wgpu logged passes, but no draw in any of them. If Bevy still draws, wgpu has \
            changed the log lines for draws that `frame_log.rs` reads",
        )
    } else {
        None
    }
}

/// One line for each label whose work differs from the expected one. The
/// first line is a hint if the frame as a whole looks as if `wgpu`'s log
/// lines had changed.
pub(crate) fn complaints(passes: &[EncodedPass], expected: &[PassWork<'_>]) -> Vec<String> {
    let found = work_by_label(passes);
    let hint = hint_at_the_wording(passes, expected);
    let mut complaints: Vec<String> = hint.into_iter().map(str::to_string).collect();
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

#[cfg(test)]
mod tests {
    use super::{complaints, EncodedPass};

    fn pass(label: &str, draws: usize) -> EncodedPass {
        EncodedPass {
            label: label.to_string(),
            draws,
            instances: draws,
        }
    }

    #[test]
    fn passes_without_any_draw_point_at_the_wording_of_wgpu() {
        let passes = [pass("main pass", 0), pass("tonemapping", 0)];

        let complaints = complaints(&passes, &[("main pass", 1, 2, 2), ("tonemapping", 1, 1, 1)]);

        assert_eq!(complaints.len(), 3, "{complaints:#?}");
        assert!(
            complaints[0].contains("no draw in any of them"),
            "{complaints:#?}"
        );
    }

    #[test]
    fn one_pass_that_draws_is_enough_for_no_such_hint() {
        let passes = [pass("main pass", 0), pass("tonemapping", 1)];

        let complaints = complaints(&passes, &[("main pass", 1, 2, 2), ("tonemapping", 1, 1, 1)]);

        assert_eq!(
            complaints,
            ["`main pass`: 1 with 0 draws of 0 instances, where 1 with 2 draws of 2 instances are expected"]
        );
    }
}

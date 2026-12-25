//! The acceleration structures that command lists write, and the contents
//! their submission replaces.

use alloc::collections::BTreeMap;
use alloc::sync::Arc;
use alloc::vec::Vec;

use super::recorder::{CommandList, CommandRecorder};
use super::Completion;
use crate::accel::{AccelerationStructure, BuildRecord, Generation, Live};

/// A recorded build, copy or deserialization into a structure.
#[derive(Clone, Debug)]
pub(super) struct StructureWrite {
    destination: Arc<AccelerationStructure>,
    generation: Arc<Generation>,
}

/// The last write of one structure in a submission.
struct LastWrite {
    write: StructureWrite,
    /// The contents the submission replaces.
    replaced: Vec<Live>,
}

/// What one submission does to the structures it writes.
pub(super) struct SubmittedWrites(Vec<LastWrite>);

impl SubmittedWrites {
    /// The last write of each structure that `lists`, submitted in this
    /// order, write. The lists go on holding all of their writes, so what
    /// they write and replace themselves stays alive with them.
    pub(super) fn of(lists: &[CommandList]) -> Self {
        let mut last = BTreeMap::new();
        for write in lists.iter().flat_map(|list| &list.structure_writes) {
            last.insert(Arc::as_ptr(&write.destination).addr(), write);
        }
        let without_replaced = |write: &StructureWrite| LastWrite {
            write: write.clone(),
            replaced: Vec::new(),
        };
        Self(last.into_values().map(without_replaced).collect())
    }

    /// Picks the contents to replace, for a submission about to be made on
    /// the timeline of `completion`. Once it is made, another timeline's
    /// work that comes after it could finish and look like earlier work.
    pub(super) fn pick_replaced(&mut self, completion: &Arc<Completion>) {
        for LastWrite { write, replaced } in &mut self.0 {
            *replaced = write.destination.replaced_on(completion);
        }
    }

    /// Notes in each structure that the submission of `value` was made, and
    /// returns what it replaces, which must live until it finishes.
    pub(super) fn note_submitted(self, completion: &Arc<Completion>, value: u64) -> Vec<Live> {
        let mut all_replaced = Vec::new();
        for LastWrite { write, replaced } in self.0 {
            let written = Live::new(completion, value, write.generation);
            write.destination.note_submitted(&replaced, written);
            all_replaced.extend(replaced);
        }
        all_replaced
    }
}

impl CommandRecorder<'_> {
    /// Notes that a command just recorded leaves `record` in `destination`,
    /// and keeps it and what the record names alive.
    pub(super) fn note_structure_write(
        &mut self,
        destination: &Arc<AccelerationStructure>,
        record: BuildRecord,
    ) {
        self.structure_writes.push(StructureWrite {
            destination: destination.clone(),
            generation: record.generation.clone(),
        });
        destination.note_build(record);
    }
}

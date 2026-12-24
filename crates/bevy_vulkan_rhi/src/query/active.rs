//! The queries active in one command list, so begin and end pair up as
//! Vulkan requires.

use alloc::vec::Vec;

use ash::vk;

use super::QueryError;

/// One query in one pool, on one vertex stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QueryId {
    /// The pool.
    pub pool: vk::QueryPool,
    /// The query's index in the pool.
    pub query: u32,
    /// The stream a transform feedback query counts; 0 for other queries.
    pub stream: u32,
}

/// Where a query began: inside the numbered rendering instance of the list,
/// or outside rendering when `None`.
type Scope = Option<u32>;

#[derive(Clone, Copy, Debug)]
struct Active {
    id: QueryId,
    /// How many queries it uses, from its own on: one for each view.
    count: u32,
    kind: vk::QueryType,
    scope: Scope,
    /// Whether it covers a video encode or decode yet.
    coded: bool,
}

/// The queries begun and not yet ended in one list.
#[derive(Debug, Default)]
pub struct ActiveQueries {
    active: Vec<Active>,
}

impl ActiveQueries {
    /// Records that `id`, of type `kind`, begins in `scope` and uses
    /// `count` queries. At most one query of each type is active at a
    /// time, or for transform feedback, one on each stream.
    pub fn begin(
        &mut self,
        id: QueryId,
        count: u32,
        kind: vk::QueryType,
        scope: Scope,
    ) -> Result<(), QueryError> {
        let same_place = |query: &Active| query.kind == kind && query.id.stream == id.stream;
        if self.active.iter().any(same_place) {
            return Err(QueryError::Invalid(
                "a query of this type is already active",
            ));
        }
        if self.any_in(id.pool, id.query, count) {
            return Err(QueryError::Invalid("the query is already active"));
        }
        self.active.push(Active {
            id,
            count,
            kind,
            scope,
            coded: false,
        });
        Ok(())
    }

    /// Records that `id` ends in `scope`, which must be where it began, on
    /// the stream it began on.
    pub fn end(&mut self, id: QueryId, scope: Scope) -> Result<(), QueryError> {
        let index = self
            .active
            .iter()
            .position(|query| query.id.pool == id.pool && query.id.query == id.query)
            .ok_or(QueryError::Invalid("the query isn't active in this list"))?;
        if self.active[index].id.stream != id.stream {
            return Err(QueryError::Invalid(
                "a stream query ends on the stream it began on",
            ));
        }
        if self.active[index].scope != scope {
            return Err(QueryError::Invalid(
                "a query ends in the rendering instance, or outside rendering, where it began",
            ));
        }
        self.active.swap_remove(index);
        Ok(())
    }

    /// Whether one of `count` queries from `first` in `pool` is active.
    pub fn any_in(&self, pool: vk::QueryPool, first: u32, count: u32) -> bool {
        let end = first.saturating_add(count);
        self.active.iter().any(|active| {
            let used = active.id.query;
            let used_end = used.saturating_add(active.count);
            active.id.pool == pool && first < used_end && used < end
        })
    }

    /// Records an encode or decode, which the active query, if any, covers.
    /// A query covers at most one.
    pub fn note_coding(&mut self) -> Result<(), QueryError> {
        if self.active.iter().any(|query| query.coded) {
            return Err(QueryError::Invalid(
                "a video query covers one encode or decode",
            ));
        }
        for query in &mut self.active {
            query.coded = true;
        }
        Ok(())
    }

    /// How many queries are active.
    pub fn count(&self) -> usize {
        self.active.len()
    }

    /// Refuses to finish a list with queries still active.
    pub fn check_finished(&self) -> Result<(), QueryError> {
        match self.count() {
            0 => Ok(()),
            count => Err(QueryError::StillActive(count)),
        }
    }
}

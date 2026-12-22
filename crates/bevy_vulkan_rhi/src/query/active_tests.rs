//! Unit tests for tracking a list's active queries.

use ash::vk::{self, Handle};

use super::active::{ActiveQueries, QueryId};
use super::QueryError;

const OCCLUSION: vk::QueryType = vk::QueryType::OCCLUSION;
const STATISTICS: vk::QueryType = vk::QueryType::PIPELINE_STATISTICS;
const FEEDBACK: vk::QueryType = vk::QueryType::VIDEO_ENCODE_FEEDBACK_KHR;

fn id(pool: u64, query: u32) -> QueryId {
    QueryId {
        pool: vk::QueryPool::from_raw(pool),
        query,
    }
}

#[test]
fn queries_end_where_they_began() {
    let mut active = ActiveQueries::default();
    active.begin(id(1, 0), OCCLUSION, Some(3)).unwrap();
    assert_eq!(active.count(), 1);
    assert_eq!(
        active.end(id(1, 0), Some(4)),
        Err(QueryError::Invalid(
            "a query ends in the rendering instance, or outside rendering, where it began"
        ))
    );
    assert!(active.end(id(1, 0), None).is_err());
    assert_eq!(active.end(id(1, 0), Some(3)), Ok(()));
    assert_eq!(active.count(), 0);
}

#[test]
fn one_query_of_each_type_is_active_at_a_time() {
    let mut active = ActiveQueries::default();
    active.begin(id(1, 0), OCCLUSION, None).unwrap();
    assert!(active.begin(id(2, 5), OCCLUSION, None).is_err());
    assert!(active.begin(id(1, 0), OCCLUSION, None).is_err());
    active.begin(id(3, 0), STATISTICS, None).unwrap();
    assert_eq!(active.count(), 2);
}

#[test]
fn only_active_queries_end() {
    let mut active = ActiveQueries::default();
    assert_eq!(
        active.end(id(1, 0), None),
        Err(QueryError::Invalid("the query isn't active in this list"))
    );
    active.begin(id(1, 0), OCCLUSION, None).unwrap();
    assert!(active.end(id(1, 1), None).is_err());
}

#[test]
fn the_list_finishes_with_no_query_active() {
    let mut active = ActiveQueries::default();
    assert_eq!(active.check_finished(), Ok(()));
    active.begin(id(1, 0), OCCLUSION, None).unwrap();
    assert_eq!(active.check_finished(), Err(QueryError::StillActive(1)));
}

#[test]
fn a_query_covers_one_coding_operation() {
    let mut active = ActiveQueries::default();
    assert_eq!(active.note_coding(), Ok(()));
    assert_eq!(active.note_coding(), Ok(()), "no query is active");
    active.begin(id(1, 0), FEEDBACK, None).unwrap();
    assert_eq!(active.note_coding(), Ok(()));
    assert_eq!(
        active.note_coding(),
        Err(QueryError::Invalid(
            "a video query covers one encode or decode"
        ))
    );
    active.end(id(1, 0), None).unwrap();
    active.begin(id(1, 1), FEEDBACK, None).unwrap();
    assert_eq!(active.note_coding(), Ok(()), "a new query");
}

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
        stream: 0,
    }
}

#[test]
fn queries_end_where_they_began() {
    let mut active = ActiveQueries::default();
    active.begin(id(1, 0), 1, OCCLUSION, Some(3)).unwrap();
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
    active.begin(id(1, 0), 1, OCCLUSION, None).unwrap();
    assert!(active.begin(id(2, 5), 1, OCCLUSION, None).is_err());
    assert!(active.begin(id(1, 0), 1, OCCLUSION, None).is_err());
    active.begin(id(3, 0), 1, STATISTICS, None).unwrap();
    assert_eq!(active.count(), 2);
}

#[test]
fn only_active_queries_end() {
    let mut active = ActiveQueries::default();
    assert_eq!(
        active.end(id(1, 0), None),
        Err(QueryError::Invalid("the query isn't active in this list"))
    );
    active.begin(id(1, 0), 1, OCCLUSION, None).unwrap();
    assert!(active.end(id(1, 1), None).is_err());
}

#[test]
fn the_list_finishes_with_no_query_active() {
    let mut active = ActiveQueries::default();
    assert_eq!(active.check_finished(), Ok(()));
    active.begin(id(1, 0), 1, OCCLUSION, None).unwrap();
    assert_eq!(active.check_finished(), Err(QueryError::StillActive(1)));
}

#[test]
fn finds_active_queries_in_a_range_of_their_pool() {
    let mut active = ActiveQueries::default();
    active.begin(id(1, 4), 1, OCCLUSION, None).unwrap();
    let cases = [
        (1, 4, 1, true),
        (1, 0, 5, true),
        (1, 0, 4, false),
        (1, 5, 3, false),
        (2, 4, 1, false),
    ];
    for (pool, first, count, expected) in cases {
        let pool = vk::QueryPool::from_raw(pool);
        assert_eq!(
            active.any_in(pool, first, count),
            expected,
            "{count} from {first} in {pool:?}"
        );
    }
    active.end(id(1, 4), None).unwrap();
    assert!(!active.any_in(vk::QueryPool::from_raw(1), 4, 1));
}

#[test]
fn finds_the_queries_an_active_one_uses_for_its_views() {
    let mut active = ActiveQueries::default();
    active.begin(id(1, 4), 3, OCCLUSION, Some(1)).unwrap();
    let pool = vk::QueryPool::from_raw(1);
    for (first, count, expected) in [(0, 4, false), (3, 2, true), (6, 1, true), (7, 1, false)] {
        let found = active.any_in(pool, first, count);
        assert_eq!(found, expected, "{count} from {first}");
    }
}

#[test]
fn a_query_ends_on_the_stream_it_began_on() {
    let on_stream = |stream| QueryId { stream, ..id(1, 0) };
    let kind = vk::QueryType::TRANSFORM_FEEDBACK_STREAM_EXT;
    let mut active = ActiveQueries::default();
    active.begin(on_stream(2), 1, kind, None).unwrap();
    assert_eq!(
        active.end(on_stream(0), None),
        Err(QueryError::Invalid(
            "a stream query ends on the stream it began on"
        ))
    );
    assert_eq!(active.end(on_stream(2), None), Ok(()));
}

#[test]
fn each_stream_has_its_own_active_query() {
    let kind = vk::QueryType::TRANSFORM_FEEDBACK_STREAM_EXT;
    let on_stream = |query, stream| QueryId {
        stream,
        ..id(1, query)
    };
    let mut active = ActiveQueries::default();
    active.begin(on_stream(0, 0), 1, kind, None).unwrap();
    assert_eq!(active.begin(on_stream(1, 1), 1, kind, None), Ok(()));
    assert_eq!(
        active.begin(on_stream(2, 1), 1, kind, None),
        Err(QueryError::Invalid(
            "a query of this type is already active"
        ))
    );
    assert_eq!(
        active.begin(on_stream(0, 2), 1, kind, None),
        Err(QueryError::Invalid("the query is already active")),
        "one query can't count two streams"
    );
    assert_eq!(active.end(on_stream(0, 0), None), Ok(()));
    assert_eq!(active.end(on_stream(1, 1), None), Ok(()));
    assert_eq!(active.count(), 0);
}

#[test]
fn a_query_covers_one_coding_operation() {
    let mut active = ActiveQueries::default();
    assert_eq!(active.note_coding(), Ok(()));
    assert_eq!(active.note_coding(), Ok(()), "no query is active");
    active.begin(id(1, 0), 1, FEEDBACK, None).unwrap();
    assert_eq!(active.note_coding(), Ok(()));
    assert_eq!(
        active.note_coding(),
        Err(QueryError::Invalid(
            "a video query covers one encode or decode"
        ))
    );
    active.end(id(1, 0), None).unwrap();
    active.begin(id(1, 1), 1, FEEDBACK, None).unwrap();
    assert_eq!(active.note_coding(), Ok(()), "a new query");
}

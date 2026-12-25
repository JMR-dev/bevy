use bevy_platform::collections::{HashMap, HashSet};
use serde_test::{assert_de_tokens_error, assert_tokens, Token};

#[test]
fn map_is_serialized_as_a_map() {
    // With one entry, the order doesn't matter.
    let map = HashMap::from([(1_u8, true)]);
    let tokens = [
        Token::Map { len: Some(1) },
        Token::U8(1),
        Token::Bool(true),
        Token::MapEnd,
    ];
    assert_tokens(&map, &tokens);
}

#[test]
fn set_is_serialized_as_a_sequence() {
    let set = HashSet::from([1_u8]);
    let tokens = [Token::Seq { len: Some(1) }, Token::U8(1), Token::SeqEnd];
    assert_tokens(&set, &tokens);
}

#[test]
fn other_data_is_refused() {
    let tokens = [Token::Bool(true)];
    assert_de_tokens_error::<HashMap<u8, bool>>(
        &tokens,
        "invalid type: boolean `true`, expected a map",
    );
    assert_de_tokens_error::<HashSet<u8>>(
        &tokens,
        "invalid type: boolean `true`, expected a sequence",
    );
}

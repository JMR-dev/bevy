use super::rules::AccelError;
use super::serial::{SerializedHeader, HEADER_SIZE};

fn header_bytes(serialized: u64, deserialized: u64, handles: u64) -> Vec<u8> {
    let mut bytes: Vec<u8> = (0..32).collect();
    for value in [serialized, deserialized, handles] {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    bytes
}

#[test]
fn a_header_reads_its_version_and_sizes() {
    let header = SerializedHeader::parse(&header_bytes(4096, 2048, 0)).unwrap();
    assert_eq!(header.version[0], 0);
    assert_eq!(header.version[31], 31);
    assert_eq!(header.serialized_size, 4096);
    assert_eq!(header.deserialized_size, 2048);
    assert_eq!(header.bottom_level_count, 0);
}

#[test]
fn a_header_is_fifty_six_bytes() {
    assert_eq!(HEADER_SIZE, 56);
    assert_eq!(header_bytes(0, 0, 0).len(), HEADER_SIZE);
}

#[test]
fn a_short_header_is_refused() {
    let bytes = header_bytes(4096, 2048, 0);
    assert!(matches!(
        SerializedHeader::parse(&bytes[..HEADER_SIZE - 1]),
        Err(AccelError::TooSmall { needed: 56, .. })
    ));
}

#[test]
fn a_header_larger_than_its_data_is_refused() {
    let bytes = header_bytes(HEADER_SIZE as u64 - 1, 2048, 0);
    assert!(matches!(
        SerializedHeader::parse(&bytes),
        Err(AccelError::Invalid(_))
    ));
}

#[test]
fn handles_must_fit_in_the_serialized_size() {
    let bytes = header_bytes(HEADER_SIZE as u64 + 8, 2048, 2);
    assert!(matches!(
        SerializedHeader::parse(&bytes),
        Err(AccelError::Invalid(_))
    ));
    let fits = header_bytes(HEADER_SIZE as u64 + 16, 2048, 2);
    assert_eq!(
        SerializedHeader::parse(&fits).unwrap().bottom_level_count,
        2
    );
}

#[test]
fn an_empty_structure_is_refused() {
    assert!(matches!(
        SerializedHeader::parse(&header_bytes(4096, 0, 0)),
        Err(AccelError::Invalid(_))
    ));
}

#[test]
fn each_refusal_says_what_is_wrong() {
    let overrun = Err(AccelError::Invalid(
        "a serialized structure's handles overrun its size",
    ));
    let no_size = Err(AccelError::Invalid("a serialized structure has no size"));
    let parse = |serialized, deserialized, handles| {
        SerializedHeader::parse(&header_bytes(serialized, deserialized, handles)).map(|_| ())
    };
    assert_eq!(
        SerializedHeader::parse(&[0; HEADER_SIZE - 1]),
        Err(AccelError::TooSmall {
            what: "a serialized header",
            size: 55,
            needed: 56,
        })
    );
    assert_eq!(parse(4096, 0, 0), no_size);
    assert_eq!(parse(HEADER_SIZE as u64 - 1, 2048, 0), overrun);
    assert_eq!(parse(HEADER_SIZE as u64 + 15, 2048, 2), overrun);
    // Without a size and with handles past the data: the size is named.
    assert_eq!(parse(0, 0, 1), no_size);
}

#[test]
fn a_header_alone_is_a_whole_structure() {
    let header = SerializedHeader::parse(&header_bytes(HEADER_SIZE as u64, 1, 0)).unwrap();
    assert_eq!(header.serialized_size, 56);
}

#[test]
fn handle_counts_too_large_to_add_up_are_refused() {
    let overrun = Err(AccelError::Invalid(
        "a serialized structure's handles overrun its size",
    ));
    // Eight bytes a handle don't fit 64 bits, or do and the header doesn't.
    for handles in [u64::MAX, u64::MAX / 8 + 1, u64::MAX / 8] {
        let parsed = SerializedHeader::parse(&header_bytes(u64::MAX, 2048, handles));
        assert_eq!(parsed.map(|_| ()), overrun, "{handles}");
    }
}

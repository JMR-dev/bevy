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

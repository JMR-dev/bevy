//! Unit tests for the pipeline cache envelope.

use super::envelope::{unwrap, wrap, CacheIdentity, EnvelopeError, HEADER_LEN};

const CAP: usize = 1 << 20;

fn identity() -> CacheIdentity {
    CacheIdentity {
        vendor_id: 0x10de,
        device_id: 0x2684,
        driver_version: 0x9b15_4000,
        pipeline_cache_uuid: [7; 16],
    }
}

fn payload() -> Vec<u8> {
    (0..=255).collect()
}

#[test]
fn wrapped_payloads_unwrap_unchanged() {
    let file = wrap(&identity(), &payload());
    assert_eq!(file.len(), HEADER_LEN + 256);
    assert_eq!(unwrap(&identity(), &file, CAP), Ok(payload().as_slice()));
    let empty = wrap(&identity(), &[]);
    assert_eq!(unwrap(&identity(), &empty, CAP), Ok(&[][..]));
}

#[test]
fn every_truncation_is_refused() {
    let file = wrap(&identity(), &payload());
    for len in 0..file.len() {
        let result = unwrap(&identity(), &file[..len], CAP);
        assert!(
            matches!(
                result,
                Err(EnvelopeError::Truncated | EnvelopeError::LengthMismatch)
            ),
            "{len}: {result:?}"
        );
    }
}

#[test]
fn trailing_bytes_are_refused() {
    let mut file = wrap(&identity(), &payload());
    file.push(0);
    assert_eq!(
        unwrap(&identity(), &file, CAP),
        Err(EnvelopeError::LengthMismatch)
    );
}

#[test]
fn other_files_are_refused_by_magic() {
    let mut file = wrap(&identity(), &payload());
    file[0] ^= 0xff;
    assert_eq!(
        unwrap(&identity(), &file, CAP),
        Err(EnvelopeError::BadMagic)
    );
}

#[test]
fn another_device_or_driver_is_refused() {
    let file = wrap(&identity(), &payload());
    let cases = [
        (
            CacheIdentity {
                vendor_id: 0x1002,
                ..identity()
            },
            "vendor",
        ),
        (
            CacheIdentity {
                device_id: 1,
                ..identity()
            },
            "device",
        ),
        (
            CacheIdentity {
                driver_version: 1,
                ..identity()
            },
            "driver version",
        ),
        (
            CacheIdentity {
                pipeline_cache_uuid: [8; 16],
                ..identity()
            },
            "pipeline cache UUID",
        ),
    ];
    for (other, field) in cases {
        assert_eq!(
            unwrap(&other, &file, CAP),
            Err(EnvelopeError::Mismatch(field))
        );
    }
}

#[test]
fn any_flipped_byte_is_caught() {
    let file = wrap(&identity(), &payload());
    for index in 8..file.len() {
        let mut tampered = file.clone();
        tampered[index] ^= 0x01;
        assert!(
            unwrap(&identity(), &tampered, CAP).is_err(),
            "byte {index} flipped unnoticed"
        );
    }
}

#[test]
fn files_over_the_cap_are_refused_before_reading() {
    let file = wrap(&identity(), &payload());
    assert_eq!(
        unwrap(&identity(), &file, file.len() - 1),
        Err(EnvelopeError::TooLarge)
    );
}

#[test]
fn a_length_field_past_the_file_is_refused() {
    let mut file = wrap(&identity(), &payload());
    let length_at = HEADER_LEN - 32 - 8;
    file[length_at..length_at + 8].copy_from_slice(&u64::MAX.to_le_bytes());
    assert_eq!(
        unwrap(&identity(), &file, CAP),
        Err(EnvelopeError::LengthMismatch)
    );
}

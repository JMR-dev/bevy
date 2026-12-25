//! A canary for NVIDIA 620.85.02 writing encode feedback as 32-bit words
//! when asked for 64-bit ones (see "Encode feedback is read as 32-bit
//! words" in `device/workarounds.rs`). It reads one feedback query both
//! ways, bypassing the workaround in `QueryPool::results`, and prints
//! whether the bug is still there. It passes either way.

use alloc::string::String;
use alloc::vec::Vec;

use ash::vk;

use super::encode_test_support::{encode_device, encode_fixture, feedback_pool, Frame};
use crate::query::QueryPool;
use crate::test_support::TestDevice;

const CANARY: &str = "nvidia-encode-feedback-64bit";
/// Each feedback query's words: offset, bytes written, status.
const WORDS: usize = 3;

/// What the 64-bit read of a feedback query shows.
#[derive(Debug, PartialEq, Eq)]
enum Reading {
    /// The 32-bit values, packed in pairs into 64-bit words: the bug.
    Packed,
    /// The same values as the 32-bit read: fixed.
    Matching,
    /// Neither.
    Unexpected,
}

impl Reading {
    fn of(wide: [u64; WORDS], narrow: [u32; WORDS]) -> Self {
        let [offset, written, status] = narrow.map(u64::from);
        if wide == [offset, written, status] {
            Self::Matching
        } else if wide[0] == offset | written << 32 && wide[WORDS - 1] == status {
            Self::Packed
        } else {
            Self::Unexpected
        }
    }

    fn label(&self) -> &'static str {
        match self {
            Self::Packed => "present",
            Self::Matching => "fixed",
            Self::Unexpected => "unexpected",
        }
    }
}

/// Query 0's words, read as `T` with `flags` and a stride of `WORDS`
/// values.
fn raw_words<T: Copy + Default>(
    test: &TestDevice,
    pool: &QueryPool,
    flags: vk::QueryResultFlags,
) -> [T; WORDS] {
    let mut words = [[T::default(); WORDS]];
    // SAFETY: query 0 is in the pool and was waited for; one stride holds
    // its two values and status at the width `flags` names.
    unsafe {
        test.device
            .raw()
            .get_query_pool_results(pool.raw(), 0, &mut words, flags)
    }
    .unwrap();
    words[0]
}

/// Prints the canary's machine-readable line, with both readings.
#[expect(
    clippy::print_stdout,
    reason = "the device-test run script reads CANARY lines from test output"
)]
fn report(wide: [u64; WORDS], narrow: [u32; WORDS]) {
    let label = Reading::of(wide, narrow).label();
    let narrow = hex(&narrow.map(u64::from));
    let wide = hex(&wide);
    println!("CANARY {CANARY}: {label} (32-bit [{narrow}], 64-bit [{wide}])");
}

/// `words` in hexadecimal with `0x` prefixes, on one line.
fn hex(words: &[u64]) -> String {
    let words: Vec<String> = words.iter().map(|word| format!("{word:#x}")).collect();
    words.join(", ")
}

#[test]
#[ignore = "needs a Vulkan device"]
fn canary_nvidia_encode_feedback_64bit() {
    let Some(test) = encode_device("canary_nvidia_encode_feedback_64bit") else {
        return;
    };
    let fixture = encode_fixture(&test);
    let frame = Frame::new(&test, &fixture);
    let feedback = feedback_pool(&test);
    frame.encode_with_feedback(&fixture, &feedback);

    let status = vk::QueryResultFlags::WITH_STATUS_KHR;
    let narrow: [u32; WORDS] = raw_words(&test, &feedback, status);
    let wide: [u64; WORDS] = raw_words(&test, &feedback, status | vk::QueryResultFlags::TYPE_64);
    assert_eq!(narrow[2], 1, "VK_QUERY_RESULT_STATUS_COMPLETE_KHR");
    assert!(narrow[1] > 0, "bytes written: {narrow:?}");
    report(wide, narrow);
    drop((frame, feedback, fixture));
    test.finish();
}

#[test]
fn readings_tell_packed_words_from_matching_ones() {
    let narrow = [0, 0x129, 1];
    assert_eq!(Reading::of([0x129 << 32, 0, 1], narrow), Reading::Packed);
    assert_eq!(Reading::of([0, 0x129, 1], narrow), Reading::Matching);
    assert_eq!(Reading::of([0, 0, 1], narrow), Reading::Unexpected);
}

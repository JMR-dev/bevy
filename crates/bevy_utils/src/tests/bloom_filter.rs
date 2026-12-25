use crate::BloomFilter;

const INSERTED: u32 = 100;
const PROBES: u32 = 10_000;

/// The share of values that a filter with 1,024 bits claims to have, although it doesn't.
fn false_positive_rate<const K: usize>() -> f64 {
    let mut filter = BloomFilter::<16, K>::new();
    for value in 0..INSERTED {
        filter.insert(&value);
    }
    let found = (INSERTED..INSERTED + PROBES)
        .filter(|value| filter.contains(value))
        .count();
    found as f64 / f64::from(PROBES)
}

#[test]
fn finds_every_inserted_value() {
    let mut filter = BloomFilter::<3, 5>::default();
    assert!((0..150_u32).all(|value| !filter.contains(&value)));
    for value in 0..150_u32 {
        filter.insert(&value);
    }
    assert!((0..150_u32).all(|value| filter.contains(&value)));
}

/// With `n` values, `m` bits and `K` functions, the expected rate is `(1 - e^(-K * n / m))^K`, see
/// <https://en.wikipedia.org/wiki/Bloom_filter#Probability_of_false_positives>. That is 3.1% for
/// two functions and 1.1% for four. The hashes are the same in each run, so the rates are too.
#[test]
fn false_positives_are_as_rare_as_expected() {
    let two = false_positive_rate::<2>();
    assert!((0.021..0.047).contains(&two), "{two}");
    let four = false_positive_rate::<4>();
    assert!((0.007..0.017).contains(&four), "{four}");
}

#[test]
fn check_insert_tells_whether_the_value_was_there() {
    let mut filter = BloomFilter::<2>::new();
    assert!(!filter.check_insert(&"first"));
    assert!(filter.contains(&"first"));
    assert!(filter.check_insert(&"first"));
    assert!(!filter.check_insert(&"second"));
    assert!(filter.contains(&"second"));
}

#[test]
#[should_panic(expected = "size must be at least 1")]
fn refuses_to_have_no_bits() {
    let _ = BloomFilter::<0>::new();
}

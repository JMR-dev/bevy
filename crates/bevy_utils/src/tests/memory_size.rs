use crate::memory_size::{MemorySize, MemoryUnit};
use alloc::string::ToString;

const KILO: u64 = 1 << 10;
const MEGA: u64 = 1 << 20;
const GIGA: u64 = 1 << 30;
const TERA: u64 = 1 << 40;

#[test]
fn each_unit_starts_at_one() {
    for (bytes, unit, text) in [
        (0, MemoryUnit::Bytes, "0 B"),
        (KILO - 1, MemoryUnit::Bytes, "1023 B"),
        (KILO, MemoryUnit::Kilobytes, "1.00 KiB"),
        (MEGA - 1, MemoryUnit::Kilobytes, "1024.00 KiB"),
        (MEGA, MemoryUnit::Megabytes, "1.00 MiB"),
        (GIGA - 1, MemoryUnit::Megabytes, "1024.00 MiB"),
        (GIGA, MemoryUnit::Gigabytes, "1.00 GiB"),
        (TERA - 1, MemoryUnit::Gigabytes, "1024.00 GiB"),
        (TERA, MemoryUnit::Terabytes, "1.00 TiB"),
        (2500 * TERA, MemoryUnit::Terabytes, "2500.00 TiB"),
    ] {
        let size = MemorySize(bytes);
        assert_eq!(size.appropriate_unit(), unit, "{bytes}");
        assert_eq!(size.to_string(), text);
    }
}

#[test]
fn units_are_powers_of_1024() {
    let size = MemorySize(5 * TERA / 2);
    assert_eq!(size.as_terabytes(), 2.5);
    assert_eq!(size.as_gigabytes(), 2_560.0);
    assert_eq!(size.as_megabytes(), 2_621_440.0);
    assert_eq!(size.as_kilobytes(), 2_684_354_560.0);

    let size = MemorySize::new(1_536);
    assert_eq!(size, MemorySize(1_536));
    assert_eq!(size.as_bytes(), 1_536);
    assert_eq!(size.as_kilobytes(), 1.5);
}

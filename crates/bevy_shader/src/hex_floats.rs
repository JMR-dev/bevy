//! Rewrites hexadecimal floats, such as `0x1.8p3`, in decimal.
//!
//! wesl 0.6 reads their exponents as powers of 16, where WGSL has powers of 2,
//! so `0x1p4` is 65536 to it instead of 16. It also panics on some of them, or
//! makes them infinite in optimized builds.

use crate::nesting::blank_comments;

/// `source` with its hexadecimal floats that have an exponent in decimal, or
/// `None` if it has none. Fails if one is too large for its type.
pub(crate) fn in_decimal(source: &str) -> Result<Option<String>, String> {
    // Comments are blanked in place, so both have the same positions.
    let code = blank_comments(source);
    let mut decimal = String::new();
    let mut copied = 0;
    for (start, number) in hex_floats(&code) {
        let end = start + number.length;
        // The type's suffix comes after, and is kept.
        if number.value > largest(&code[end..]) {
            return Err(format!("the number `{}` is too large", &code[start..end]));
        }
        decimal.push_str(&source[copied..start]);
        decimal.push_str(&format!("{:?}", number.value));
        copied = end;
    }
    if copied == 0 {
        return Ok(None);
    }
    decimal.push_str(&source[copied..]);
    Ok(Some(decimal))
}

/// The largest number of the type that the suffix in front of `rest` names.
fn largest(rest: &str) -> f64 {
    match rest.as_bytes() {
        [b'f', ..] => f64::from(f32::MAX),
        [b'h', ..] => 65504.0,
        _ => f64::MAX,
    }
}

/// A hexadecimal float with an exponent.
struct HexFloat {
    /// How many bytes it has, without its suffix.
    length: usize,
    value: f64,
}

/// All hexadecimal floats with an exponent in `code`, and where they start.
/// This goes from one name or number to the next, as the lexer does, since a
/// name can hold what looks like a number.
fn hex_floats(code: &str) -> Vec<(usize, HexFloat)> {
    let mut found = Vec::new();
    let mut position = 0;
    while let Some(next) = code[position..].chars().next() {
        let rest = &code[position..];
        let is_number = |text: &str| text.starts_with(is_digit);
        position += if is_number(rest) || rest.strip_prefix('.').is_some_and(is_number) {
            let length = match hex_float(rest) {
                Some(number) => {
                    let length = number.length;
                    found.push((position, number));
                    length
                }
                None => other_number_length(rest),
            };
            length + suffix_length(&rest[length..])
        } else {
            length_of(rest, is_in_name).max(next.len_utf8())
        };
    }
    found
}

/// Whether the lexer takes `c` for a decimal digit. It takes those of every
/// script, but then refuses the number.
fn is_digit(c: char) -> bool {
    c.is_numeric() && !c.is_alphabetic()
}

/// Whether names can hold `c`, which may be more than WGSL allows.
fn is_in_name(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// How many bytes `text` starts with whose characters are all `wanted`.
fn length_of(text: &str, wanted: impl Fn(char) -> bool) -> usize {
    text.find(|c| !wanted(c)).unwrap_or(text.len())
}

/// The length of the number `code` starts with, if it isn't a [`HexFloat`],
/// without its suffix.
fn other_number_length(code: &str) -> usize {
    if code.starts_with("0x") || code.starts_with("0X") {
        return 2 + length_of(&code[2..], |c| c.is_ascii_hexdigit() || c == '.');
    }
    let mantissa = length_of(code, |c| is_digit(c) || c == '.');
    let rest = &code[mantissa..];
    if let Some(exponent) = rest.strip_prefix(['e', 'E']) {
        let digits = exponent.strip_prefix(['+', '-']).unwrap_or(exponent);
        let length = length_of(digits, is_digit);
        if length > 0 {
            return code.len() - digits.len() + length;
        }
    }
    // Integers have no zeros in front, so each of these is a number, and the
    // last one starts a hexadecimal one.
    let only_zeros = length_of(code, |c| c == '0') == mantissa;
    if only_zeros && rest.starts_with(['x', 'X']) {
        return mantissa - 1;
    }
    mantissa
}

/// The length of the suffix of a number's type that `rest` starts with, if any.
fn suffix_length(rest: &str) -> usize {
    ["lf", "li", "lu", "f", "h", "i", "u"]
        .iter()
        .find(|suffix| rest.starts_with(**suffix))
        .map_or(0, |suffix| suffix.len())
}

/// The hexadecimal float with an exponent that `code` starts with, if any.
fn hex_float(code: &str) -> Option<HexFloat> {
    let digits = code
        .strip_prefix("0x")
        .or_else(|| code.strip_prefix("0X"))?;
    let is_hex = |c: char| c.is_ascii_hexdigit();
    let (whole, rest) = digits.split_at(length_of(digits, is_hex));
    let (part, rest) = match rest.strip_prefix('.') {
        Some(after) => after.split_at(length_of(after, is_hex)),
        None => ("", rest),
    };
    if whole.is_empty() && part.is_empty() {
        return None;
    }
    let exponent = rest.strip_prefix(['p', 'P'])?;
    let (is_negative, exponent) = match exponent.as_bytes().first()? {
        b'-' => (true, &exponent[1..]),
        b'+' => (false, &exponent[1..]),
        _ => (false, exponent),
    };
    let exponent_length = length_of(exponent, |c| c.is_ascii_digit());
    if exponent_length == 0 {
        return None;
    }
    // Only one with more digits than an i64 holds fails to parse.
    let size: i64 = exponent[..exponent_length].parse().unwrap_or(i64::MAX);
    let power = if is_negative { -size } else { size };
    Some(HexFloat {
        length: code.len() - exponent.len() + exponent_length,
        value: value_of(whole, part, power),
    })
}

/// The number with these hexadecimal digits before and after its point, times
/// 2 to the `power`. It is rounded once, unless it is as small as subnormal
/// numbers.
fn value_of(whole: &str, part: &str, power: i64) -> f64 {
    let mut mantissa: u64 = 0;
    let mut power = power;
    for digit in whole.chars().chain(part.chars()) {
        let digit = u64::from(digit.to_digit(16).unwrap_or(0));
        if mantissa >> 60 == 0 {
            mantissa = mantissa << 4 | digit;
        } else {
            // There is no room left. The lowest bit is far below the ones that
            // are kept, and tells rounding that there was more.
            mantissa |= u64::from(digit != 0);
            power = power.saturating_add(4);
        }
    }
    let part_bits = i64::try_from(part.len()).unwrap_or(i64::MAX / 4) * 4;
    if mantissa == 0 {
        return 0.0;
    }
    scale(mantissa as f64, power.saturating_sub(part_bits))
}

/// `value` times 2 to the `power`. Powers past those of numbers are out of
/// reach in one step from a mantissa of 64 bits.
fn scale(value: f64, power: i64) -> f64 {
    let power = power.clamp(-2_200, 2_200) as i32;
    let step = power / 3;
    value * 2_f64.powi(step) * 2_f64.powi(step) * 2_f64.powi(power - 2 * step)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn value(number: &str) -> f64 {
        let float = hex_float(number).unwrap();
        assert_eq!(float.length, number.len(), "{number}");
        float.value
    }

    #[test]
    fn exponents_are_powers_of_two() {
        for (number, expected) in [
            ("0x1p0", 1.0),
            ("0x1p4", 16.0),
            ("0X1P+10", 1024.0),
            ("0x1p-1", 0.5),
            ("0x1.8p1", 3.0),
            ("0xa.8p-2", 2.625),
            ("0x.8p1", 1.0),
            ("0x10.p1", 32.0),
            ("0x1p0010", 1024.0),
            ("0x1.fffffep+127", f64::from(f32::MAX)),
            ("0x1.fffffffffffffp+1023", f64::MAX),
            ("0x1p-1074", 5e-324),
            ("0x0p999", 0.0),
            ("0x0.0p-99999999999999999999", 0.0),
            ("0x1p-99999999999999999999", 0.0),
            ("0x1p99999999999999999999", f64::INFINITY),
        ] {
            assert_eq!(value(number), expected, "{number}");
        }
    }

    #[test]
    fn long_mantissas_are_rounded_once() {
        // 2^53 + 1 is between two numbers, and more makes it round up.
        assert_eq!(value("0x20000000000001p0"), 9_007_199_254_740_992.0);
        let barely_more = format!("0x20000000000001.{}1p0", "0".repeat(40));
        assert_eq!(value(&barely_more), 9_007_199_254_740_994.0);
        let long = format!("0x1{}p-4000", "0".repeat(1_000));
        assert_eq!(value(&long), 1.0);
        let small = format!("0x0.{}1p4004", "0".repeat(1_000));
        assert_eq!(value(&small), 1.0);
    }

    /// Goes through numbers of all sizes, and writes them with all their bits.
    #[test]
    fn every_number_is_read_as_written() {
        let mut bits: u64 = 0x9e37_79b9_7f4a_7c15;
        for _ in 0..10_000 {
            bits ^= bits << 13;
            bits ^= bits >> 7;
            bits ^= bits << 17;
            let number = f64::from_bits(bits & !(1 << 63));
            let (power, digits) = (bits >> 52 & 0x7ff, bits & ((1 << 52) - 1));
            let text = match power {
                0x7ff => continue,
                0 => format!("0x0.{digits:013x}p-1022"),
                _ => format!("0x1.{digits:013x}p{}", power as i64 - 1023),
            };
            assert_eq!(value(&text), number, "{text}");
        }
    }

    #[test]
    fn only_numbers_with_an_exponent_are_rewritten() {
        for (source, expected) in [
            ("a = 0x1p4;", "a = 16.0;"),
            ("0x1p1f+0x1p-1h", "2.0f+0.5h"),
            ("f(0x1p2,0x1p3)", "f(4.0,8.0)"),
            ("0x1p1lf", "2.0lf"),
            ("é/*0x1p4*/0x1p4", "é/*0x1p4*/16.0"),
            // Not WGSL, but the lexer reads two numbers here.
            ("1u0x1p4", "1u16.0"),
            ("0x1u0x1p4", "0x1u16.0"),
            ("00x1p4", "016.0"),
            ("0100x1p4+0x1p4", "0100x1p4+16.0"),
            ("00f0x1p4", "00f16.0"),
            ("\u{663}f0x1p4", "\u{663}f16.0"),
            ("1.5e-3f0x1p4", "1.5e-3f16.0"),
            ("0x1p10x1p4", "1024.0x1p4"),
        ] {
            assert_eq!(in_decimal(source).unwrap().as_deref(), Some(expected));
        }
        for source in [
            "0x1",
            "0x1.8",
            "0xp4",
            "0x.p4",
            "0x1p",
            "0x1p+",
            "1e4",
            "a0x1p4",
            "_0x1p4",
            "é0x1p4",
            "x1p4",
            "a.f0x1p4",
            "a1.f0x1p4",
            "// 0x1p4",
            "",
        ] {
            assert_eq!(in_decimal(source), Ok(None), "{source}");
        }
    }

    /// Reading the rest again for each zero would take minutes.
    #[test]
    fn long_runs_of_zeros_are_read_once() {
        let zeros = "0".repeat(1 << 20);
        assert_eq!(in_decimal(&zeros), Ok(None));
        let rewritten = in_decimal(&format!("{zeros}0x1p4")).unwrap().unwrap();
        assert_eq!(rewritten, format!("{zeros}16.0"));
    }

    #[test]
    fn numbers_too_large_for_their_type_are_refused() {
        for number in ["0x1p1024", "0x1p128f", "0x1p16h", "0x1p99999999999lf"] {
            let refusal = in_decimal(number).unwrap_err();
            assert!(refusal.contains("is too large"), "{refusal}");
        }
        for number in ["0x1p1023", "0x1p127f", "0x1p15h", "0x1p1023lf"] {
            assert!(in_decimal(number).unwrap().is_some(), "{number}");
        }
    }
}

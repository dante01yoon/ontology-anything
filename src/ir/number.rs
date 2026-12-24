//! A number read exactly: whole numbers as integers, never through `f64`, which rounds
//! past 2^53 and would make neighbouring 19-digit ids one id. Every reader of number text,
//! every comparison and the one conversion to JSON share [`Num`].

use serde_json::Value;
use std::cmp::Ordering;

/// Whole numbers up to here are exact as `f64`.
const EXACT_F64: u128 = 1 << 53;

/// A whole number, or one with a fraction (or past `i128`, or not finite).
#[derive(Debug, Clone, Copy)]
pub enum Num {
    Int(i128),
    Float(f64),
}

/// Why a [`Num`] does not fit a JSON number: past `i64`/`u64` (or not finite).
pub const OUT_OF_RANGE: &str = "out_of_range";
/// Why a [`Num`] is no integer: it has a fraction.
pub const NOT_INTEGER: &str = "not_integer";

impl Num {
    /// A whole `f64` is the integer it holds.
    pub fn from_f64(f: f64) -> Self {
        // `i128::MAX as f64` is 2^127, one past the largest integer.
        if f.fract() == 0.0 && f.abs() < i128::MAX as f64 {
            Num::Int(f as i128)
        } else {
            Num::Float(f)
        }
    }

    pub fn as_f64(self) -> f64 {
        match self {
            Num::Int(i) => i as f64,
            Num::Float(f) => f,
        }
    }

    pub fn is_integer(self) -> bool {
        matches!(self, Num::Int(_))
    }

    pub fn negated(self) -> Self {
        match self {
            Num::Int(i) => i.checked_neg().map_or(Num::Float(-(i as f64)), Num::Int),
            Num::Float(f) => Num::Float(-f),
        }
    }

    /// The number a JSON value holds, or the plain number its text spells.
    pub fn of_value(v: &Value) -> Option<Self> {
        match v {
            Value::Number(n) => Self::of_json(n),
            Value::String(s) => parse(s).map(|p| p.num),
            _ => None,
        }
    }

    pub fn of_json(n: &serde_json::Number) -> Option<Self> {
        n.as_i64()
            .map(|i| Num::Int(i.into()))
            .or_else(|| n.as_u64().map(|u| Num::Int(u.into())))
            .or_else(|| n.as_f64().map(Self::from_f64))
    }

    /// The one way a number becomes JSON. As an integer it fits `i64` or `u64`, or says why
    /// not ([`OUT_OF_RANGE`], [`NOT_INTEGER`]). As a number it is an `f64` up to 2^53, an
    /// exact integer up to `u64`, and the nearest `f64` past that; infinity is
    /// [`OUT_OF_RANGE`], never `null`.
    pub fn to_json(self, integer: bool) -> Result<Value, &'static str> {
        let whole = |i: i128| {
            i64::try_from(i)
                .map(Value::from)
                .or_else(|_| u64::try_from(i).map(Value::from))
                .map_err(|_| OUT_OF_RANGE)
        };
        let float = |f: f64| {
            serde_json::Number::from_f64(f)
                .map(Value::Number)
                .ok_or(OUT_OF_RANGE)
        };
        match self {
            Num::Int(i) if integer => whole(i),
            Num::Int(i) if i.unsigned_abs() <= EXACT_F64 => float(i as f64),
            Num::Int(i) => whole(i).or_else(|_| float(i as f64)),
            Num::Float(f) if integer && f.abs() < i128::MAX as f64 => Err(NOT_INTEGER),
            Num::Float(_) if integer => Err(OUT_OF_RANGE),
            Num::Float(f) => float(f),
        }
    }

    /// Equal as integers, or within 1e-9 when a side has a fraction.
    pub fn same(self, other: Self) -> bool {
        match (self, other) {
            (Num::Int(a), Num::Int(b)) => a == b,
            (Num::Int(_), Num::Float(f)) | (Num::Float(f), Num::Int(_))
                if f.abs() >= EXACT_F64 as f64 =>
            {
                false
            }
            (a, b) => a.as_f64() == b.as_f64() || (a.as_f64() - b.as_f64()).abs() < 1e-9,
        }
    }
}

impl PartialEq for Num {
    fn eq(&self, other: &Self) -> bool {
        self.partial_cmp(other) == Some(Ordering::Equal)
    }
}

/// Integers compare as integers; `f64` is used only when a side has a fraction.
impl PartialOrd for Num {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        match (self, other) {
            (Num::Int(a), Num::Int(b)) => Some(a.cmp(b)),
            (a, b) => a.as_f64().partial_cmp(&b.as_f64()),
        }
    }
}

/// A number read from text. Two are equal when they are the same number, however written.
#[derive(Debug, Clone)]
pub struct Parsed {
    pub num: Num,
    /// The JSON number is the nearest `f64` and spells other digits than the text
    /// (`1234567890123456.78`). Trailing zeros (`0.10`) are no other digits.
    pub rounded: bool,
    /// The nearest `f64` spells other digits, whether or not an integer holds them.
    pub differs_as_f64: bool,
    /// Written as digits alone, without a fraction or an exponent.
    pub digits_only: bool,
    /// The number spelled plainly: `-1234.5`.
    plain: Plain,
}

/// Significant digits, times a power of ten.
#[derive(Debug, Clone, PartialEq)]
struct Plain {
    negative: bool,
    digits: String,
    exp: i64,
}

impl PartialEq for Parsed {
    fn eq(&self, other: &Self) -> bool {
        self.plain == other.plain
    }
}

impl Parsed {
    pub fn negated(mut self) -> Self {
        self.num = self.num.negated();
        self.plain.negative = !self.plain.negative;
        self
    }

    /// Up to 15 digits an `f64` spells what the source did; more may be what is left of a
    /// longer number.
    fn lost_digits(&self) -> bool {
        self.plain.digits.len() > 15
    }

    /// The number with a `.` decimal mark and no grouping, exactly as many digits as read.
    pub fn plain_text(&self) -> String {
        let Plain {
            negative,
            digits,
            exp,
        } = &self.plain;
        let sign = if *negative { "-" } else { "" };
        let point = digits.len() as i64 + exp;
        if digits.is_empty() {
            "0".to_string()
        } else if *exp >= 0 && point <= 40 {
            format!("{sign}{digits}{}", "0".repeat(*exp as usize))
        } else if *exp < 0 && point > 0 {
            let (whole, fraction) = digits.split_at(point as usize);
            format!("{sign}{whole}.{fraction}")
        } else if *exp < 0 && point > -20 {
            format!("{sign}0.{}{digits}", "0".repeat(-point as usize))
        } else {
            format!("{sign}{digits}e{exp}")
        }
    }
}

/// Reads `[+-]digits[.digits][e[+-]digits]`, spaces around it aside. `None` for anything
/// else, such as grouping marks, `inf` or `0x10`.
pub fn parse(text: &str) -> Option<Parsed> {
    parse_scaled(text, 0)
}

/// [`parse`] of `text` times 10^`power`, worked out on the digits: `1.5` and 6 is the
/// integer 1500000.
pub fn parse_scaled(text: &str, power: i64) -> Option<Parsed> {
    let t = text.trim();
    let (negative, t) = match t.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, t.strip_prefix('+').unwrap_or(t)),
    };
    let all_digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    let (mantissa, exponent) = match t.find(['e', 'E']) {
        Some(at) => (&t[..at], Some(&t[at + 1..])),
        None => (t, None),
    };
    let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    if (whole.is_empty() && fraction.is_empty()) || !all_digits(whole) || !all_digits(fraction) {
        return None;
    }
    let exponent_value = match exponent {
        None => 0,
        Some(e) => {
            let (down, d) = match e.strip_prefix('-') {
                Some(d) => (true, d),
                None => (false, e.strip_prefix('+').unwrap_or(e)),
            };
            if d.is_empty() || !all_digits(d) {
                return None;
            }
            // Past nine digits every number is infinite or zero.
            let n = d.parse::<i64>().unwrap_or(i64::MAX).min(999_999_999);
            if down {
                -n
            } else {
                n
            }
        }
    };
    let all = format!("{whole}{fraction}");
    let digits = all.trim_start_matches('0');
    let kept = digits.trim_end_matches('0');
    let exp = exponent_value + power - fraction.len() as i64 + (digits.len() - kept.len()) as i64;
    let plain = Plain {
        negative: negative && !kept.is_empty(),
        digits: kept.to_string(),
        exp: if kept.is_empty() { 0 } else { exp },
    };
    let sign = if negative { "-" } else { "" };
    let float = || format!("{sign}{kept}e{exp}").parse::<f64>().ok();
    let num = if kept.is_empty() {
        Num::Int(0)
    } else if exp >= 0 && kept.len() as i64 + exp <= 39 {
        match format!("{sign}{kept}{}", "0".repeat(exp as usize)).parse::<i128>() {
            Ok(i) => Num::Int(i),
            Err(_) => Num::Float(float()?),
        }
    } else {
        Num::Float(float()?)
    };
    let f = num.as_f64();
    let differs_as_f64 = !kept.is_empty() && f.is_finite() && !spells(f, kept, exp);
    // An integer a JSON number holds exactly is never rounded.
    let fits = |i: i128| i64::try_from(i).is_ok() || u64::try_from(i).is_ok();
    let rounded = differs_as_f64 && !matches!(num, Num::Int(i) if fits(i));
    Some(Parsed {
        num,
        rounded,
        differs_as_f64,
        digits_only: exponent.is_none() && fraction.is_empty() && power == 0,
        plain,
    })
}

/// True when the shortest spelling of `f` has the significant digits `digits` times
/// 10^`exp`.
fn spells(f: f64, digits: &str, exp: i64) -> bool {
    let text = format!("{:e}", f.abs());
    let Some((mantissa, e)) = text.split_once('e') else {
        return false;
    };
    let shown = mantissa.replace('.', "");
    let fraction = shown.len() as i64 - 1;
    shown == digits && e.parse::<i64>().is_ok_and(|e| e - fraction == exp)
}

/// The integer a JSON number with a fraction mark or an exponent (`1e18`, `5.0`) states, or
/// why it states none. Past 2^53 more than 15 digits may be the rounding of another number
/// (`123456789012345678.99`), so they are [`OUT_OF_RANGE`].
pub fn integer_of_float(n: &serde_json::Number) -> Result<Value, &'static str> {
    let p = parse(&n.to_string()).ok_or(NOT_INTEGER)?;
    if p.lost_digits() && p.num.as_f64().abs() > EXACT_F64 as f64 {
        return Err(OUT_OF_RANGE);
    }
    p.num.to_json(true)
}

/// The `meta.warnings` line for `n` numbers of `place` that are [`Parsed::rounded`].
pub fn rounded_line(place: &str, n: usize) -> String {
    tracing::info!(place, count = n, "numbers rounded to the nearest one");
    format!("{place}: {n} value(s) rounded to the nearest number (more digits than a number holds)")
}

/// The JSON value of a plain number no schema types: a number, or the text as written when
/// no JSON number holds it (see [`fitting`]). `None` when `text` is no number.
pub fn value_or_text(text: &str) -> Option<Value> {
    let p = parse(text)?;
    Some(
        fitting(&p, true)
            .or_else(|| fitting(&p, false))
            .unwrap_or_else(|| Value::String(text.trim().to_string())),
    )
}

/// `p` as a JSON integer (`integer`) or number, or `None` when that would be another
/// number: an integer past `u64`, `1e400`, a fraction so long that the nearest `f64` is
/// whole (`123456789012345678.99`).
pub fn fitting(p: &Parsed, integer: bool) -> Option<Value> {
    if p.rounded && Num::from_f64(p.num.as_f64()).is_integer() {
        return None;
    }
    p.num.to_json(integer).ok()
}

/// True when `text` is a plain number that no JSON number holds (see [`fitting`]).
pub fn is_past_json(text: &str) -> bool {
    may_not_fit(text)
        && parse(text).is_some_and(|p| fitting(&p, true).or_else(|| fitting(&p, false)).is_none())
}

/// True when `text` is a plain number whose nearest `f64` spells other digits.
pub fn is_rounded(text: &str) -> bool {
    may_not_fit(text) && parse(text).is_some_and(|p| p.rounded)
}

/// True when `text`, a number a parser gave as `f64`, may have had more digits in its
/// source, or other ones (`9007199254740993.0`). An integer (`i64`, `u64`) never has.
pub fn may_have_lost_digits(text: &str) -> bool {
    text.contains(['.', 'e']) && parse(text).is_some_and(|p| p.lost_digits())
}

/// True for a number past 2^53.
pub fn is_large(text: &str) -> bool {
    parse(text).is_some_and(|p| p.num.as_f64().abs() > EXACT_F64 as f64)
}

/// Up to 15 digits without an exponent always read exactly: a cheap test before parsing.
fn may_not_fit(text: &str) -> bool {
    text.len() > 15 || text.contains(['e', 'E'])
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn json_of(text: &str, integer: bool) -> Result<String, &'static str> {
        let v = parse(text).expect(text).num.to_json(integer)?;
        Ok(v.to_string())
    }

    #[test]
    fn integers_keep_every_digit_up_to_u64_and_say_why_past_it() {
        for (text, want) in [
            ("9007199254740991", Ok("9007199254740991")),
            ("9007199254740993", Ok("9007199254740993")),
            ("9007199254740993.0", Ok("9007199254740993")),
            ("9223372036854775807", Ok("9223372036854775807")),
            ("9223372036854775808", Ok("9223372036854775808")),
            ("18446744073709551615", Ok("18446744073709551615")),
            ("18446744073709551616", Err(OUT_OF_RANGE)),
            ("-9223372036854775808", Ok("-9223372036854775808")),
            ("-9223372036854775809", Err(OUT_OF_RANGE)),
            ("1e400", Err(OUT_OF_RANGE)),
            ("1e40", Err(OUT_OF_RANGE)),
            ("1.2e18", Ok("1200000000000000000")),
            ("123456789012345678.99", Err(NOT_INTEGER)),
            ("1.5", Err(NOT_INTEGER)),
            ("-0.0", Ok("0")),
        ] {
            assert_eq!(json_of(text, true).as_deref(), want.as_deref(), "{text}");
        }
    }

    #[test]
    fn numbers_are_f64_up_to_2_pow_53_and_exact_integers_past_it() {
        for (text, want) in [
            ("1200", Ok("1200.0")),
            ("9007199254740992", Ok("9007199254740992.0")),
            ("9007199254740993", Ok("9007199254740993")),
            ("18446744073709551615", Ok("18446744073709551615")),
            ("0.10", Ok("0.1")),
            ("1e400", Err(OUT_OF_RANGE)),
            ("-1e400", Err(OUT_OF_RANGE)),
        ] {
            assert_eq!(json_of(text, false).as_deref(), want.as_deref(), "{text}");
        }
        for text in ["inf", "NaN", "", ".", "1e", "0x10", "1,200", "--1", "1.2.3"] {
            assert_eq!(parse(text), None, "{text}");
        }
    }

    #[test]
    fn rounding_is_told_apart_from_trailing_zeros() {
        for (text, rounded) in [
            ("1234567890123456.78", true),
            ("123456789012345678.99", true),
            ("0.1234567890123456789", true),
            ("0.10", false),
            ("5.10", false),
            ("0.30000000000000004", false),
            ("6.022e23", false),
            ("1e40", false),
            ("9007199254740993", false),
            ("12345678901234567890123", true),
            ("0.000", false),
        ] {
            assert_eq!(parse(text).unwrap().rounded, rounded, "{text}");
        }
    }

    #[test]
    fn scaling_works_on_the_digits() {
        let scaled = |t, p| parse_scaled(t, p).unwrap();
        assert_eq!(scaled("1.5", 6).num, Num::Int(1_500_000));
        assert_eq!(
            scaled("9007199254740.993", 3).num,
            Num::Int(9_007_199_254_740_993)
        );
        assert_eq!(scaled("1.23456", 3).num.as_f64(), 1234.56);
        assert!(scaled("1e308", 6).num.as_f64().is_infinite());
        assert_eq!(
            scaled("1234567890123456.78", 0).plain_text(),
            "1234567890123456.78"
        );
        assert_eq!(scaled("0.05", 0).plain_text(), "0.05");
        assert_eq!(scaled("-1.50", 3).plain_text(), "-1500");
    }

    #[test]
    fn text_without_a_schema_is_a_number_only_when_one_holds_it() {
        assert_eq!(
            value_or_text("1212345678901234561"),
            Some(json!(1212345678901234561_i64))
        );
        assert_eq!(value_or_text("1.50"), Some(json!(1.5)));
        for text in ["18446744073709551616", "1e400", "123456789012345678.99"] {
            assert_eq!(value_or_text(text), Some(json!(text)));
        }
        assert_eq!(value_or_text("abc"), None);
    }

    #[test]
    fn neighbours_compare_as_integers() {
        let n = |v: Value| Num::of_value(&v).unwrap();
        assert!(n(json!(9_007_199_254_740_993_i64)) > n(json!(9_007_199_254_740_992_i64)));
        assert!(n(json!(9_007_199_254_740_993_i64)) > n(json!(9_007_199_254_740_992.0)));
        assert!(n(json!(100000)) == n(json!(100000.0)));
        assert!(n(json!(2)) > n(json!(1.5)));
        assert!(!n(json!(u64::MAX)).same(n(json!(u64::MAX - 1))));
        assert!(!n(json!("123456789012345678.99")).same(n(json!(123456789012345680_i64))));
    }
}

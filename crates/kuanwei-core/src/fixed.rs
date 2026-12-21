use crate::error::{KwError, KwResult};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;
use std::ops::{Add, Neg, Sub};

/// Exact fixed-point decimal with 6 fractional digits (micro-units: 10^6).
/// All arithmetic uses exact i128 with explicit half-up rounding, avoiding
/// IEEE-754 binary floating-point drift across multi-level BOM & cost rollups.
pub const SCALE: i128 = 1_000_000;
pub const SCALE_DIGITS: usize = 6;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Hash)]
pub struct Fixed(pub i128);

impl Fixed {
    pub const ZERO: Fixed = Fixed(0);
    pub const ONE: Fixed = Fixed(SCALE);

    pub fn from_int(v: i64) -> Self {
        Self((v as i128) * SCALE)
    }

    pub fn from_scaled(raw: i128) -> Self {
        Self(raw)
    }

    pub fn raw(self) -> i128 {
        self.0
    }

    pub fn is_zero(self) -> bool {
        self.0 == 0
    }

    pub fn is_negative(self) -> bool {
        self.0 < 0
    }

    pub fn abs(self) -> Self {
        Self(self.0.abs())
    }

    pub fn max(self, other: Self) -> Self {
        if self.0 >= other.0 { self } else { other }
    }

    pub fn min(self, other: Self) -> Self {
        if self.0 <= other.0 { self } else { other }
    }

    pub fn checked_add(self, rhs: Self) -> KwResult<Self> {
        self.0
            .checked_add(rhs.0)
            .map(Self)
            .ok_or_else(|| KwError::new("fixed-point addition overflow"))
    }

    pub fn checked_sub(self, rhs: Self) -> KwResult<Self> {
        self.0
            .checked_sub(rhs.0)
            .map(Self)
            .ok_or_else(|| KwError::new("fixed-point subtraction overflow"))
    }

    /// Exact multiplication with half-up rounding to 6 decimal places.
    pub fn checked_mul(self, rhs: Self) -> KwResult<Self> {
        let prod = self
            .0
            .checked_mul(rhs.0)
            .ok_or_else(|| KwError::new("fixed-point multiplication overflow"))?;
        Ok(Self(div_round_half_up(prod, SCALE)))
    }

    /// Exact division with half-up rounding to 6 decimal places.
    pub fn checked_div(self, rhs: Self) -> KwResult<Self> {
        if rhs.0 == 0 {
            return Err(KwError::new("division by zero"));
        }
        let num = self
            .0
            .checked_mul(SCALE)
            .ok_or_else(|| KwError::new("fixed-point division overflow"))?;
        Ok(Self(div_round_half_up(num, rhs.0)))
    }

    /// Round to specified decimal places (0..=6) using half-up rounding.
    pub fn round_dp(self, dp: u32) -> Self {
        if dp >= SCALE_DIGITS as u32 {
            return self;
        }
        let factor = 10_i128.pow(SCALE_DIGITS as u32 - dp);
        let q = div_round_half_up(self.0, factor);
        Self(q * factor)
    }

    /// Ceiling to an integer multiple of `multiple` (both positive).
    pub fn ceil_to_multiple(self, multiple: Self) -> KwResult<Self> {
        if multiple.0 <= 0 {
            return Err(KwError::new("multiple must be strictly positive"));
        }
        if self.0 <= 0 {
            return Ok(Self::ZERO);
        }
        let rem = self.0 % multiple.0;
        if rem == 0 {
            Ok(self)
        } else {
            let add = multiple.0 - rem;
            self.0
                .checked_add(add)
                .map(Self)
                .ok_or_else(|| KwError::new("ceil_to_multiple overflow"))
        }
    }

    /// Parse exact decimal string (supports optional sign, integer, fractional, and scientific e/E notation).
    pub fn parse_str(s: &str) -> KwResult<Self> {
        let trimmed = s.trim();
        if trimmed.is_empty() {
            return Err(KwError::new("empty decimal string"));
        }
        let lower = trimmed.to_ascii_lowercase();
        if lower == "nan" || lower == "inf" || lower == "-inf" || lower == "+inf" || lower == "infinity" {
            return Err(KwError::new(format!("invalid non-finite number: {}", trimmed)));
        }

        let (neg, rest) = if let Some(r) = lower.strip_prefix('-') {
            (true, r)
        } else if let Some(r) = lower.strip_prefix('+') {
            (false, r)
        } else {
            (false, lower.as_str())
        };

        let (mantissa, exp10): (&str, i32) = if let Some((m, e)) = rest.split_once('e') {
            let e_val: i32 = e
                .parse()
                .map_err(|_| KwError::new(format!("invalid exponent in number: {}", trimmed)))?;
            (m, e_val)
        } else {
            (rest, 0)
        };

        let (int_part, frac_part) = if let Some((i, f)) = mantissa.split_once('.') {
            (i, f)
        } else {
            (mantissa, "")
        };

        if int_part.is_empty() && frac_part.is_empty() {
            return Err(KwError::new(format!("invalid decimal: {}", trimmed)));
        }
        if !int_part.bytes().all(|b| b.is_ascii_digit())
            || !frac_part.bytes().all(|b| b.is_ascii_digit())
        {
            return Err(KwError::new(format!("invalid decimal digits: {}", trimmed)));
        }

        let combined = format!("{}{}", int_part, frac_part);
        let digits_val: i128 = combined
            .parse()
            .map_err(|_| KwError::new(format!("decimal magnitude overflow: {}", trimmed)))?;

        // Value is digits_val * 10^(exp10 - frac_part.len()).
        // We want scaled = Value * 10^SCALE_DIGITS = digits_val * 10^(exp10 - frac_len + SCALE_DIGITS)
        let shift = exp10 - (frac_part.len() as i32) + (SCALE_DIGITS as i32);
        let scaled = if shift >= 0 {
            let p = 10_i128
                .checked_pow(shift as u32)
                .ok_or_else(|| KwError::new(format!("decimal overflow: {}", trimmed)))?;
            digits_val
                .checked_mul(p)
                .ok_or_else(|| KwError::new(format!("decimal overflow: {}", trimmed)))?
        } else {
            let neg_shift = (-shift) as u32;
            if neg_shift > 38 {
                0
            } else {
                let p = 10_i128.pow(neg_shift);
                div_round_half_up(digits_val, p)
            }
        };

        Ok(Self(if neg { -scaled } else { scaled }))
    }

    pub fn to_decimal_string(self) -> String {
        let neg = self.0 < 0;
        let abs = self.0.unsigned_abs();
        let scale_u = SCALE as u128;
        let int_part = abs / scale_u;
        let frac_part = abs % scale_u;
        if frac_part == 0 {
            if neg && int_part > 0 {
                format!("-{}", int_part)
            } else {
                format!("{}", int_part)
            }
        } else {
            let frac_str = format!("{:06}", frac_part);
            let trimmed = frac_str.trim_end_matches('0');
            if neg {
                format!("-{}.{}", int_part, trimmed)
            } else {
                format!("{}.{}", int_part, trimmed)
            }
        }
    }

    pub fn to_f64(self) -> f64 {
        self.to_decimal_string().parse::<f64>().unwrap_or(0.0)
    }
}

/// Exact integer division with half-up rounding (away from zero on exact ties).
pub fn div_round_half_up(num: i128, den: i128) -> i128 {
    let neg = (num < 0) ^ (den < 0);
    let n = num.unsigned_abs();
    let d = den.unsigned_abs();
    let q = n / d;
    let r = n % d;
    let rounded = if r.saturating_mul(2) >= d { q + 1 } else { q };
    if neg {
        -(rounded as i128)
    } else {
        rounded as i128
    }
}

impl Add for Fixed {
    type Output = Self;
    fn add(self, rhs: Self) -> Self {
        Self(self.0 + rhs.0)
    }
}

impl Sub for Fixed {
    type Output = Self;
    fn sub(self, rhs: Self) -> Self {
        Self(self.0 - rhs.0)
    }
}

impl Neg for Fixed {
    type Output = Self;
    fn neg(self) -> Self {
        Self(-self.0)
    }
}

impl fmt::Display for Fixed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.to_decimal_string())
    }
}

impl Serialize for Fixed {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        // Emit exact integer when fractional part is zero, else clean rounded decimal f64.
        if self.0 % SCALE == 0 {
            let i = (self.0 / SCALE) as i64;
            serializer.serialize_i64(i)
        } else {
            serializer.serialize_f64(self.to_f64())
        }
    }
}

impl<'de> Deserialize<'de> for Fixed {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let v = serde_json::Value::deserialize(deserializer)?;
        match v {
            serde_json::Value::Number(n) => {
                Fixed::parse_str(&n.to_string()).map_err(serde::de::Error::custom)
            }
            serde_json::Value::String(s) => {
                Fixed::parse_str(&s).map_err(serde::de::Error::custom)
            }
            _ => Err(serde::de::Error::custom(
                "expected numeric value or decimal string",
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_decimal_addition_no_fp_drift() {
        let a = Fixed::parse_str("0.1").unwrap();
        let b = Fixed::parse_str("0.2").unwrap();
        let c = Fixed::parse_str("0.3").unwrap();
        assert_eq!(a + b, c);
        assert_eq!((a + b).to_decimal_string(), "0.3");
    }

    #[test]
    fn exact_mul_div_and_ceil() {
        let q = Fixed::parse_str("10").unwrap();
        let scrap = Fixed::parse_str("0.05").unwrap();
        // yield mode: 10 / (1 - 0.05) = 10 / 0.95 = 10.526316
        let res = q.checked_div(Fixed::ONE - scrap).unwrap();
        assert_eq!(res.to_decimal_string(), "10.526316");

        let net = Fixed::parse_str("101").unwrap();
        let mult = Fixed::parse_str("25").unwrap();
        assert_eq!(net.ceil_to_multiple(mult).unwrap().to_decimal_string(), "125");
    }
}

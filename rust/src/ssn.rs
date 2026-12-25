// Copyright 2026 Roy Woods
// Research and non-clinical use only. Synthetic data only.
//
// Plaintext SSNs are never stored, returned, or logged. A value is normalised to
// nine digits and replaced by HMAC-SHA256(key, digits) plus the last four digits.

use hmac::{Hmac, Mac};
use sha2::Sha256;
use zeroize::Zeroize;

use crate::error::BrokerError;

type HmacSha256 = Hmac<Sha256>;

pub const MIN_KEY_BYTES: usize = 32;

#[derive(Clone)]
pub struct SsnTokenizer {
    key: Option<Vec<u8>>,
}

impl Drop for SsnTokenizer {
    fn drop(&mut self) {
        if let Some(key) = &mut self.key {
            key.zeroize();
        }
    }
}

impl std::fmt::Debug for SsnTokenizer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SsnTokenizer")
            .field("enabled", &self.key.is_some())
            .finish()
    }
}

impl SsnTokenizer {
    pub fn new(key: Option<Vec<u8>>) -> Result<Self, BrokerError> {
        if let Some(key) = &key {
            if key.len() < MIN_KEY_BYTES {
                return Err(BrokerError::Msg(format!(
                    "SSN key must be at least {MIN_KEY_BYTES} bytes"
                )));
            }
        }
        Ok(Self { key })
    }

    pub fn enabled(&self) -> bool {
        self.key.is_some()
    }

    pub fn normalise(value: &str) -> Result<String, BrokerError> {
        let digits: String = value.chars().filter(|c| *c != ' ' && *c != '-').collect();
        if digits.len() != 9 || !digits.chars().all(|c| c.is_ascii_digit()) {
            return Err(BrokerError::bad(
                "ssn must be 9 digits (dashes/spaces allowed)",
            ));
        }
        let area = &digits[0..3];
        let group = &digits[3..5];
        let serial = &digits[5..];
        if area == "000"
            || area == "666"
            || digits.starts_with('9')
            || group == "00"
            || serial == "0000"
        {
            return Err(BrokerError::bad("ssn is not a valid SSN pattern"));
        }
        Ok(digits)
    }

    pub fn tokenize(&self, value: &str) -> Result<(String, String), BrokerError> {
        let key = self
            .key
            .as_ref()
            .ok_or_else(|| BrokerError::bad("SSN processing is disabled: no SSN key configured"))?;
        let digits = Self::normalise(value)?;
        let mut mac = HmacSha256::new_from_slice(key).expect("hmac accepts any key length");
        mac.update(digits.as_bytes());
        let token = hex::encode(mac.finalize().into_bytes());
        let last4 = digits[digits.len() - 4..].to_string();
        Ok((token, last4))
    }
}

pub fn mask(last4: Option<&str>) -> Option<String> {
    match last4 {
        Some(v) if !v.is_empty() => Some(format!("***-**-{v}")),
        _ => None,
    }
}

/// Constant-time equality for equal-length tokens. Unequal lengths are not a match.
pub fn token_eq(a: &str, b: &str) -> bool {
    crate::util::ct_eq(a, b)
}

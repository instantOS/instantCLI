//! Local OTP generation for TOTP and HOTP, including Steam Guard's
//! non-standard encoder.
//!
//! `pass otp` shells out to `oathtool` and parses entries with shell word
//! splitting, so URIs containing unescaped spaces break even though their
//! secret is valid. Its HOTP counter update is also broken with bash 5.2+
//! and never advances when `counter` is the first query parameter. Both OTP
//! variants are therefore generated and updated here.

use anyhow::{Result, anyhow, bail};
use hmac::{Hmac, KeyInit, Mac};
use sha1::Sha1;
use sha2::{Sha256, Sha512};

const STEAM_ALPHABET: &[u8] = b"23456789BCDFGHJKMNPQRTVWXY";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Algorithm {
    Sha1,
    Sha256,
    Sha512,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum OtpKind {
    Totp,
    Hotp,
}

/// A parsed `otpauth://totp/...` or `otpauth://hotp/...` URI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct OtpAuth {
    kind: OtpKind,
    secret: Vec<u8>,
    digits: u32,
    period: u64,
    counter: Option<u64>,
    algorithm: Algorithm,
    steam: bool,
    issuer: Option<String>,
    account: Option<String>,
}

impl OtpAuth {
    /// Parse an `otpauth://totp/...` or `otpauth://hotp/...` URI.
    pub(super) fn parse(uri: &str) -> Result<Self> {
        let uri = uri.trim();
        let rest = uri
            .strip_prefix("otpauth://")
            .ok_or_else(|| anyhow!("Not an otpauth URI"))?;
        let (kind, rest) = rest
            .split_once('/')
            .ok_or_else(|| anyhow!("Invalid otpauth URI"))?;
        let kind = match kind {
            "totp" => OtpKind::Totp,
            "hotp" => OtpKind::Hotp,
            other => bail!("Unsupported otpauth type: {other}"),
        };

        let (label, query) = rest.split_once('?').unwrap_or((rest, ""));
        let (label_issuer, account) = match label.split_once(':') {
            Some((issuer, account)) => {
                (Some(percent_decode(issuer)), Some(percent_decode(account)))
            }
            None => (None, Some(percent_decode(label))),
        };
        let mut issuer = label_issuer
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string);

        let mut secret: Option<Vec<u8>> = None;
        let mut digits: u32 = 6;
        let mut period: u64 = 30;
        let mut counter: Option<u64> = None;
        let mut algorithm = Algorithm::Sha1;
        let mut steam = label_issuer
            .as_deref()
            .is_some_and(|value| value.trim().eq_ignore_ascii_case("steam"));

        for pair in query.split('&') {
            if pair.is_empty() {
                continue;
            }
            let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
            let value = percent_decode(value);
            match key.to_ascii_lowercase().as_str() {
                "secret" => secret = Some(base32_decode(&value)?),
                "digits" => {
                    digits = value
                        .parse()
                        .map_err(|_| anyhow!("Invalid digits value in otpauth URI: {value}"))?;
                    if !(1..=9).contains(&digits) {
                        bail!("Unsupported digits value in otpauth URI: {digits}");
                    }
                }
                "period" => {
                    period = value
                        .parse()
                        .map_err(|_| anyhow!("Invalid period value in otpauth URI: {value}"))?
                }
                "algorithm" => algorithm = parse_algorithm(&value)?,
                "counter" if kind == OtpKind::Hotp => {
                    counter =
                        Some(value.parse().map_err(|_| {
                            anyhow!("Invalid counter value in otpauth URI: {value}")
                        })?);
                }
                "encoder" => steam = value.eq_ignore_ascii_case("steam"),
                "issuer" => {
                    if value.eq_ignore_ascii_case("steam") {
                        steam = true;
                    }
                    if !value.trim().is_empty() {
                        issuer = Some(value);
                    }
                }
                _ => {}
            }
        }

        let account = account
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string);

        let secret = secret.ok_or_else(|| anyhow!("otpauth URI is missing a secret"))?;
        if secret.is_empty() {
            bail!("otpauth URI has an empty secret");
        }
        if kind == OtpKind::Totp && period == 0 {
            bail!("otpauth URI has a zero period");
        }
        if kind == OtpKind::Hotp && counter.is_none() {
            bail!("HOTP otpauth URI is missing a counter");
        }

        Ok(OtpAuth {
            kind,
            secret,
            digits,
            period,
            counter,
            algorithm,
            steam,
            issuer,
            account,
        })
    }

    /// Issuer from either the label prefix or the `issuer` query parameter.
    pub(super) fn issuer(&self) -> Option<&str> {
        self.issuer.as_deref()
    }

    /// Account name from the label, when present.
    pub(super) fn account(&self) -> Option<&str> {
        self.account.as_deref()
    }

    pub(super) fn kind(&self) -> OtpKind {
        self.kind
    }

    /// Generate the current TOTP code using the system clock.
    pub(super) fn generate_totp(&self) -> Result<String> {
        if self.kind != OtpKind::Totp {
            bail!("Not a TOTP otpauth URI");
        }
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|_| anyhow!("System clock is before the Unix epoch"))?
            .as_secs();
        Ok(self.generate_totp_at(now))
    }

    fn generate_totp_at(&self, unix_time: u64) -> String {
        self.generate_code(unix_time / self.period)
    }

    /// Counter value to use for the next HOTP code.
    ///
    /// pass-otp stores the last counter that was used, so the next code is
    /// generated for `counter + 1`.
    pub(super) fn next_hotp_counter(&self) -> Result<u64> {
        if self.kind != OtpKind::Hotp {
            bail!("Not an HOTP otpauth URI");
        }
        let counter = self
            .counter
            .ok_or_else(|| anyhow!("HOTP otpauth URI is missing a counter"))?;
        counter
            .checked_add(1)
            .ok_or_else(|| anyhow!("HOTP counter is exhausted"))
    }

    /// Generate the HOTP code for an explicit counter value.
    pub(super) fn generate_hotp(&self, counter: u64) -> Result<String> {
        if self.kind != OtpKind::Hotp {
            bail!("Not an HOTP otpauth URI");
        }
        Ok(self.generate_code(counter))
    }

    fn generate_code(&self, counter: u64) -> String {
        let counter = counter.to_be_bytes();
        let hmac = match self.algorithm {
            Algorithm::Sha1 => hmac_sha1(&self.secret, &counter),
            Algorithm::Sha256 => hmac_sha256(&self.secret, &counter),
            Algorithm::Sha512 => hmac_sha512(&self.secret, &counter),
        };

        // Dynamic truncation (RFC 4226).
        let offset = (hmac[hmac.len() - 1] & 0x0f) as usize;
        let full = (u32::from(hmac[offset] & 0x7f) << 24)
            | (u32::from(hmac[offset + 1]) << 16)
            | (u32::from(hmac[offset + 2]) << 8)
            | u32::from(hmac[offset + 3]);

        // The Steam Guard encoder is a TOTP convention.
        if self.kind == OtpKind::Totp && self.steam {
            steam_encode(full)
        } else {
            let modulo = 10u32.pow(self.digits);
            format!("{:0width$}", full % modulo, width = self.digits as usize)
        }
    }
}

fn steam_encode(mut full: u32) -> String {
    let mut code = String::with_capacity(5);
    for _ in 0..5 {
        let index = (full % STEAM_ALPHABET.len() as u32) as usize;
        code.push(STEAM_ALPHABET[index] as char);
        full /= STEAM_ALPHABET.len() as u32;
    }
    code
}

/// Validate an `otpauth://` URI before it is stored.
///
/// TOTP and HOTP entries are parsed and generated once so invalid secrets,
/// parameters, algorithms and counters are rejected before they reach the
/// password store. Validation never advances an HOTP counter.
pub(super) fn validate_otp_uri(uri: &str) -> Result<()> {
    let uri = uri.trim();
    if !uri.starts_with("otpauth://totp/") && !uri.starts_with("otpauth://hotp/") {
        bail!("OTP entries must start with `otpauth://totp/` or `otpauth://hotp/`");
    }

    let auth = OtpAuth::parse(uri)?;
    match auth.kind() {
        OtpKind::Totp => {
            auth.generate_totp()?;
        }
        OtpKind::Hotp => {
            let counter = auth.next_hotp_counter()?;
            auth.generate_hotp(counter)?;
        }
    }
    Ok(())
}

/// Replace the `counter` query parameter of an HOTP URI.
///
/// Only the numeric value is changed, so the secret, issuer, parameter order
/// and any other URI content stay exactly as stored.
pub(super) fn replace_hotp_counter(uri: &str, counter: u64) -> Result<String> {
    let uri = uri.trim();
    if !uri.starts_with("otpauth://hotp/") {
        bail!("Not an HOTP otpauth URI");
    }
    let (base, query) = uri
        .split_once('?')
        .ok_or_else(|| anyhow!("HOTP otpauth URI is missing a query string"))?;

    let mut replaced = false;
    let mut pairs = Vec::new();
    for pair in query.split('&') {
        let (key, _) = pair.split_once('=').unwrap_or((pair, ""));
        if key.eq_ignore_ascii_case("counter") {
            pairs.push(format!("counter={counter}"));
            replaced = true;
        } else {
            pairs.push(pair.to_string());
        }
    }

    if !replaced {
        bail!("HOTP otpauth URI is missing a counter");
    }
    Ok(format!("{base}?{}", pairs.join("&")))
}

fn parse_algorithm(value: &str) -> Result<Algorithm> {
    let normalized = value.trim().to_ascii_uppercase().replace(['-', '_'], "");
    match normalized.as_str() {
        "SHA1" => Ok(Algorithm::Sha1),
        "SHA256" => Ok(Algorithm::Sha256),
        "SHA512" => Ok(Algorithm::Sha512),
        _ => bail!("Unsupported algorithm in otpauth URI: {value}"),
    }
}

fn hmac_sha1(key: &[u8], data: &[u8]) -> Vec<u8> {
    let mut mac = Hmac::<Sha1>::new_from_slice(key).expect("HMAC accepts keys of any size");
    mac.update(data);
    mac.finalize().into_bytes().to_vec()
}

fn hmac_sha256(key: &[u8], data: &[u8]) -> Vec<u8> {
    let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("HMAC accepts keys of any size");
    mac.update(data);
    mac.finalize().into_bytes().to_vec()
}

fn hmac_sha512(key: &[u8], data: &[u8]) -> Vec<u8> {
    let mut mac = Hmac::<Sha512>::new_from_slice(key).expect("HMAC accepts keys of any size");
    mac.update(data);
    mac.finalize().into_bytes().to_vec()
}

/// Decode RFC 4648 base32 (case-insensitive, padding optional but validated).
///
/// Spaces and hyphens are ignored so human-formatted secrets still work. A
/// secret must still be a structurally valid base32 string: 6 characters, for
/// example, cannot encode a whole number of bytes and is rejected by
/// `oathtool`.
fn base32_decode(input: &str) -> Result<Vec<u8>> {
    let mut buffer: u32 = 0;
    let mut bits: u32 = 0;
    let mut data_chars = 0usize;
    let mut padding = 0usize;
    let mut padding_started = false;
    let mut output = Vec::new();

    for ch in input.chars() {
        match ch {
            ' ' | '-' => continue,
            '=' => {
                padding_started = true;
                padding += 1;
                continue;
            }
            _ => {}
        }
        if padding_started {
            bail!("Invalid base32 secret in otpauth URI: padding must be at the end");
        }
        let value = match ch {
            'A'..='Z' => ch as u32 - 'A' as u32,
            'a'..='z' => ch as u32 - 'a' as u32,
            '2'..='7' => ch as u32 - '2' as u32 + 26,
            _ => bail!("Invalid base32 character in secret: {ch:?}"),
        };
        data_chars += 1;
        buffer = (buffer << 5) | value;
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            output.push((buffer >> bits) as u8);
        }
    }

    let expected_padding = match data_chars % 8 {
        0 => 0,
        2 => 6,
        4 => 4,
        5 => 3,
        7 => 1,
        _ => bail!(
            "Invalid base32 secret in otpauth URI: {data_chars} characters is not a valid base32 length"
        ),
    };
    if padding != 0 && padding != expected_padding {
        bail!(
            "Invalid base32 secret in otpauth URI: expected {expected_padding} padding characters, found {padding}"
        );
    }

    Ok(output)
}

/// Minimal percent-decoding for otpauth query values.
fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hi = (bytes[i + 1] as char).to_digit(16);
            let lo = (bytes[i + 2] as char).to_digit(16);
            if let (Some(hi), Some(lo)) = (hi, lo) {
                out.push((hi * 16 + lo) as u8);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    // RFC 6238 test secret: ASCII "12345678901234567890" in base32.
    const RFC_SECRET: &str = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ";

    #[test]
    fn rfc6238_standard_totp() {
        let auth = OtpAuth::parse(&format!(
            "otpauth://totp/test?secret={RFC_SECRET}&digits=8&period=30"
        ))
        .unwrap();
        assert_eq!(auth.generate_totp_at(59), "94287082");
        assert_eq!(auth.generate_totp_at(1111111109), "07081804");
    }

    #[test]
    fn rfc6238_six_digits() {
        let auth = OtpAuth::parse(&format!("otpauth://totp/test?secret={RFC_SECRET}")).unwrap();
        assert_eq!(auth.digits, 6);
        assert_eq!(auth.generate_totp_at(59), "287082");
    }

    #[test]
    fn rfc4226_hotp_vectors() {
        let auth = OtpAuth::parse(&format!(
            "otpauth://hotp/test?secret={RFC_SECRET}&counter=0"
        ))
        .unwrap();
        assert_eq!(auth.kind(), OtpKind::Hotp);

        let expected = [
            "755224", "287082", "359152", "969429", "338314", "254676", "287922", "162583",
            "399871", "520489",
        ];
        for (counter, code) in expected.iter().enumerate() {
            assert_eq!(
                auth.generate_hotp(counter as u64).unwrap(),
                *code,
                "counter {counter}"
            );
        }
    }

    #[test]
    fn hotp_respects_the_digits_parameter() {
        let auth = OtpAuth::parse(&format!(
            "otpauth://hotp/test?secret={RFC_SECRET}&counter=0&digits=8"
        ))
        .unwrap();
        assert_eq!(auth.generate_hotp(0).unwrap(), "84755224");
    }

    #[test]
    fn hotp_stores_the_last_used_counter() {
        let auth = OtpAuth::parse(&format!(
            "otpauth://hotp/test?secret={RFC_SECRET}&counter=4"
        ))
        .unwrap();
        assert_eq!(auth.next_hotp_counter().unwrap(), 5);
        assert_eq!(auth.generate_hotp(5).unwrap(), "254676");
    }

    #[test]
    fn parses_hotp_counter_in_any_query_position() {
        for uri in [
            format!("otpauth://hotp/test?secret={RFC_SECRET}&counter=4&issuer=Example"),
            format!("otpauth://hotp/test?counter=4&secret={RFC_SECRET}&issuer=Example"),
        ] {
            let auth = OtpAuth::parse(&uri).unwrap();
            assert_eq!(auth.kind(), OtpKind::Hotp);
            assert_eq!(auth.next_hotp_counter().unwrap(), 5);
        }
    }

    #[test]
    fn hotp_requires_a_counter() {
        let error =
            OtpAuth::parse(&format!("otpauth://hotp/test?secret={RFC_SECRET}")).unwrap_err();
        assert!(error.to_string().contains("missing a counter"));

        let error = OtpAuth::parse(&format!(
            "otpauth://hotp/test?secret={RFC_SECRET}&counter=abc"
        ))
        .unwrap_err();
        assert!(error.to_string().contains("Invalid counter"));
    }

    #[test]
    fn replaces_only_the_hotp_counter_parameter() {
        let uri = "otpauth://hotp/Example:alice?secret=JBSWY3DPEHPK3PXP&counter=4&issuer=ACME%20Co";
        assert_eq!(
            replace_hotp_counter(uri, 5).unwrap(),
            "otpauth://hotp/Example:alice?secret=JBSWY3DPEHPK3PXP&counter=5&issuer=ACME%20Co"
        );

        let first = "otpauth://hotp/Example:alice?counter=4&secret=JBSWY3DPEHPK3PXP&issuer=Example";
        assert_eq!(
            replace_hotp_counter(first, 5).unwrap(),
            "otpauth://hotp/Example:alice?counter=5&secret=JBSWY3DPEHPK3PXP&issuer=Example"
        );
    }

    #[test]
    fn rejects_hotp_uris_without_a_counter_parameter() {
        let uri = "otpauth://hotp/Example:alice?secret=JBSWY3DPEHPK3PXP&issuer=Example";
        assert!(replace_hotp_counter(uri, 5).is_err());
    }

    #[test]
    fn steam_encoder_generates_base26_code() {
        let auth = OtpAuth::parse(&format!(
            "otpauth://totp/steam:user?secret={RFC_SECRET}&period=30&digits=5&issuer=steam&encoder=steam"
        ))
        .unwrap();
        assert!(auth.steam);
        // Cross-checked against an independent Python implementation of the
        // Steam Guard algorithm.
        assert_eq!(auth.generate_totp_at(1111111111), "5PP3V");
        assert_eq!(auth.generate_totp_at(0), "GG5F5");
    }

    #[test]
    fn steam_issuer_without_encoder_is_still_steam() {
        let auth = OtpAuth::parse(&format!(
            "otpauth://totp/Steam:user?secret={RFC_SECRET}&issuer=Steam"
        ))
        .unwrap();
        assert!(auth.steam);
    }

    #[test]
    fn steam_label_without_issuer_parameter_is_still_steam() {
        let auth =
            OtpAuth::parse(&format!("otpauth://totp/Steam:user?secret={RFC_SECRET}")).unwrap();
        assert!(auth.steam);
        assert_eq!(auth.generate_totp_at(1111111111), "5PP3V");
    }

    #[test]
    fn standard_steam_guard_uri_is_valid() {
        let uri = format!("otpauth://totp/Steam:johndoe?secret={RFC_SECRET}&issuer=Steam");
        assert!(validate_otp_uri(&uri).is_ok());
        let auth = OtpAuth::parse(&uri).unwrap();
        assert!(auth.steam);
    }

    #[test]
    fn generates_sha256_and_sha512_codes() {
        let sha256 = OtpAuth::parse(&format!(
            "otpauth://totp/test?secret={RFC_SECRET}&digits=8&period=30&algorithm=SHA256"
        ))
        .unwrap();
        assert_eq!(sha256.generate_totp_at(59), "32247374");
        assert_eq!(sha256.generate_totp_at(1111111109), "34756375");

        let sha512 = OtpAuth::parse(&format!(
            "otpauth://totp/test?secret={RFC_SECRET}&digits=8&period=30&algorithm=sha512"
        ))
        .unwrap();
        assert_eq!(sha512.generate_totp_at(59), "69342147");
        assert_eq!(sha512.generate_totp_at(1111111109), "63049338");
    }

    #[test]
    fn tolerates_unescaped_spaces_in_label_and_issuer() {
        let uri = "otpauth://totp/Shko Online's App:sales%40shko.online?secret=OFYGYRIFFJBVQ5DC&issuer=Shko Online's App&algorithm=sha1&digits=6&period=30";
        let auth = OtpAuth::parse(uri).unwrap();
        assert_eq!(auth.issuer(), Some("Shko Online's App"));
        assert_eq!(auth.account(), Some("sales@shko.online"));
        // Cross-checked against an independent Python implementation.
        assert_eq!(auth.generate_totp_at(1111111111), "427128");
    }

    #[test]
    fn rejects_unsupported_algorithms() {
        let uri = format!("otpauth://totp/test?secret={RFC_SECRET}&algorithm=SHA384");
        let error = OtpAuth::parse(&uri).unwrap_err();
        assert!(error.to_string().contains("Unsupported algorithm"));
    }

    #[test]
    fn accepts_algorithm_spelling_variants() {
        for value in ["SHA1", "sha1", "SHA-1"] {
            let uri = format!("otpauth://totp/test?secret={RFC_SECRET}&algorithm={value}");
            assert!(OtpAuth::parse(&uri).is_ok(), "{value} should be accepted");
        }
    }

    #[test]
    fn parses_issuer_and_account_metadata() {
        let auth = OtpAuth::parse(&format!(
            "otpauth://totp/ACME%20Co:alice%40example.com?secret={RFC_SECRET}&issuer=ACME%20Co"
        ))
        .unwrap();
        assert_eq!(auth.issuer(), Some("ACME Co"));
        assert_eq!(auth.account(), Some("alice@example.com"));

        let auth = OtpAuth::parse(&format!(
            "otpauth://totp/Other:alice?secret={RFC_SECRET}&issuer=ACME%20Co"
        ))
        .unwrap();
        assert_eq!(auth.issuer(), Some("ACME Co"));
        assert_eq!(auth.account(), Some("alice"));
    }

    #[test]
    fn base32_decodes_lowercase_and_spaces() {
        assert_eq!(base32_decode("gezd gnbv").unwrap(), b"12345");
    }

    #[test]
    fn base32_accepts_all_valid_unpadded_lengths() {
        for secret in ["MZ", "MZXW", "MZXW6", "MZXW6YT", "MZXW6YTB"] {
            assert!(
                base32_decode(secret).is_ok(),
                "expected {secret:?} to be valid base32"
            );
        }
    }

    #[test]
    fn base32_accepts_valid_padding() {
        assert_eq!(base32_decode("MZXW6===").unwrap(), b"foo");
        assert_eq!(base32_decode("MZXW6YQ=").unwrap(), b"foob");
        assert_eq!(base32_decode("MZXW6YTB").unwrap(), b"fooba");
    }

    #[test]
    fn rejects_base32_secrets_with_invalid_lengths() {
        for secret in ["A", "ABC", "263636", "MZXW6Y"] {
            let uri = format!("otpauth://totp/test?secret={secret}");
            let error = OtpAuth::parse(&uri).unwrap_err();
            assert!(
                error.to_string().contains("not a valid base32 length"),
                "unexpected error for {secret:?}: {error}"
            );
        }
    }

    #[test]
    fn rejects_malformed_base32_padding() {
        for secret in ["MZXW6==MZXW6", "MZ====", "MZXW6Y=="] {
            let uri = format!("otpauth://totp/test?secret={secret}");
            assert!(
                OtpAuth::parse(&uri).is_err(),
                "{secret:?} should be rejected"
            );
        }
    }

    #[test]
    fn rejects_unsupported_digit_counts() {
        for digits in ["0", "10"] {
            let uri = format!("otpauth://totp/test?secret={RFC_SECRET}&digits={digits}");
            assert!(
                OtpAuth::parse(&uri).is_err(),
                "digits={digits} should be rejected"
            );
        }
    }

    #[test]
    fn validates_otp_uris_before_storage() {
        assert!(validate_otp_uri(&format!("otpauth://totp/test?secret={RFC_SECRET}")).is_ok());
        assert!(
            validate_otp_uri(&format!(
                "otpauth://hotp/test?secret={RFC_SECRET}&counter=1"
            ))
            .is_ok()
        );
        assert!(validate_otp_uri(&format!("otpauth://hotp/test?secret={RFC_SECRET}")).is_err());
        assert!(
            validate_otp_uri(&format!(
                "otpauth://hotp/test?secret={RFC_SECRET}&counter=x"
            ))
            .is_err()
        );
        assert!(validate_otp_uri("otpauth://totp/test?secret=263636").is_err());
        assert!(validate_otp_uri("https://example.com").is_err());
    }

    #[test]
    fn rejects_unsupported_otpauth_types() {
        assert!(OtpAuth::parse("otpauth://motp/test?secret=AAAA").is_err());
        assert!(OtpAuth::parse("https://example.com").is_err());
    }
}

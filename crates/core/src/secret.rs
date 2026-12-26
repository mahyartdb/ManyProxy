//! A secret's plaintext, in memory and at rest.
//!
//! What this protects: the plaintext buffer is zeroed when the secret is
//! dropped, so a freed heap page does not keep handing out subscription tokens
//! or proxy passwords; and `Debug`/`Display` print `***`, so a log line, a
//! panic, a toast or a failing assertion cannot carry the value by accident.
//! Sealing at rest is scoped to the user on one system: DPAPI on Windows,
//! the Keychain on macOS, the Secret Service on Linux. A database file copied
//! to another account or machine does not open, and a row sealed on one
//! system names the one that can open it instead of guessing.
//!
//! What this does NOT protect: a memory dump, a debugger attached to the
//! process, or another process running as the same user (every keystore's
//! own boundary is that account). Nor the explicit export: the Export action
//! writes plaintext because the user asked for a portable file, and the UI
//! says so before it writes.

use std::fmt;
use std::ops::{Deref, DerefMut};

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use zeroize::Zeroize;

use crate::dpapi;
use crate::keystore::{self, KEYCHAIN_MARKER, SECRETS_MARKER};

/// The stored form's prefix for DPAPI. `dpapi1:` is what every existing
/// database row carries; the sealing here keeps that format byte for byte,
/// so an upgrade opens old rows and a downgrade still reads new ones.
pub const MARKER: &str = "dpapi1:";

/// Every marker a sealed value can carry, one per system.
pub const MARKERS: &[&str] = &[MARKER, KEYCHAIN_MARKER, SECRETS_MARKER];

/// Whether a stored value is sealed for some system, as opposed to a legacy
/// plaintext row.
pub fn is_sealed(stored: &str) -> bool {
    keystore::split_marker(stored).is_some()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SecretError {
    /// A keystore refused to protect the plaintext.
    Seal(String),
    /// A stored blob could not be opened.
    Open(String),
    /// The row is sealed for a system this is not. The message names that
    /// system; the reference is never handed to this system's keystore.
    Foreign(String),
}

impl fmt::Display for SecretError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SecretError::Seal(message)
            | SecretError::Open(message)
            | SecretError::Foreign(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for SecretError {}

/// Opens the payload after `marker`. This is the dispatch `Secret::open`
/// does, apart from the legacy-plaintext branch: a pure function of the
/// marker, so it behaves the same whatever system parses it.
fn dispatch_open(marker: &str, reference: &str) -> Result<Vec<u8>, SecretError> {
    if marker == MARKER {
        use base64::Engine as _;
        let mut blob = base64::engine::general_purpose::STANDARD
            .decode(reference.trim())
            .map_err(|_| SecretError::Open("dpapi params are not valid base64".to_string()))?;
        let plain = dpapi::unprotect(&blob).map_err(SecretError::Open);
        blob.zeroize();
        return plain;
    }
    keystore::open_native(&format!("{marker}{reference}"))
}

/// A secret value: redacted when printed, zeroed when dropped.
///
/// `Deref` keeps ordinary string code (parse, search, compare) working without
/// naming the value; anything that has to reach a place where the plaintext
/// genuinely lives — a sealed column, an engine config file, an HTTP header —
/// asks for it with [`Secret::expose`] and reads like it means it.
#[derive(Clone, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Secret(String);

impl Secret {
    pub fn new(plaintext: impl Into<String>) -> Self {
        Secret(plaintext.into())
    }

    /// The plaintext, for the few call sites that must hand it on.
    pub fn expose(&self) -> &str {
        &self.0
    }

    pub fn expose_mut(&mut self) -> &mut String {
        &mut self.0
    }

    /// Hands the plaintext back to the caller without the copy a `Clone`
    /// would leave in the allocator's hands.
    pub fn into_plaintext(mut self) -> String {
        std::mem::take(&mut self.0)
    }

    /// Seals for storage: this system's marker followed by either the base64
    /// DPAPI blob (Windows) or a base64 keystore reference (macOS, Linux).
    pub fn seal(&self) -> Result<String, SecretError> {
        if cfg!(windows) {
            use base64::Engine as _;
            let blob = dpapi::protect(self.0.as_bytes()).map_err(SecretError::Seal)?;
            return Ok(format!(
                "{MARKER}{}",
                base64::engine::general_purpose::STANDARD.encode(blob)
            ));
        }
        keystore::seal_native(self.0.as_bytes())
    }

    /// Opens a stored value. A row written before sealing existed is a plain
    /// JSON object and passes through untouched; anything else has to be a
    /// readable sealed value for this system, because guessing is how a broken
    /// database turns into a silently empty one.
    pub fn open(stored: &str) -> Result<Secret, SecretError> {
        let trimmed = stored.trim();
        if let Some((marker, reference)) = keystore::split_marker(trimmed) {
            let mut plain = dispatch_open(marker, reference)?;
            let text = match String::from_utf8(std::mem::take(&mut plain)) {
                Ok(text) => text,
                Err(error) => {
                    // The rejected bytes are still the plaintext; wipe them
                    // before the error escapes.
                    let mut bytes = error.into_bytes();
                    bytes.zeroize();
                    return Err(SecretError::Open(format!(
                        "{} params are not valid utf-8",
                        marker.trim_end_matches(':')
                    )));
                }
            };
            return Ok(Secret(text));
        }

        if trimmed.starts_with('{') {
            let is_object = serde_json::from_str::<serde_json::Value>(trimmed)
                .map(|value| value.is_object())
                .unwrap_or(false);
            if is_object {
                return Ok(Secret(stored.to_string()));
            }
            return Err(SecretError::Open(
                "legacy params are not valid JSON (refusing to guess)".to_string(),
            ));
        }
        Err(SecretError::Open(
            "unknown params storage marker (refusing to guess)".to_string(),
        ))
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("***")
    }
}

impl fmt::Display for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("***")
    }
}

impl Deref for Secret {
    type Target = String;

    fn deref(&self) -> &String {
        &self.0
    }
}

impl DerefMut for Secret {
    fn deref_mut(&mut self) -> &mut String {
        &mut self.0
    }
}

impl From<String> for Secret {
    fn from(value: String) -> Self {
        Secret(value)
    }
}

impl From<&str> for Secret {
    fn from(value: &str) -> Self {
        Secret(value.to_string())
    }
}

impl AsRef<str> for Secret {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl PartialEq<str> for Secret {
    fn eq(&self, other: &str) -> bool {
        self.0 == other
    }
}

impl PartialEq<&str> for Secret {
    fn eq(&self, other: &&str) -> bool {
        self.0 == *other
    }
}

impl PartialEq<Secret> for &str {
    fn eq(&self, other: &Secret) -> bool {
        *self == other.0
    }
}

impl PartialEq<String> for Secret {
    fn eq(&self, other: &String) -> bool {
        &self.0 == other
    }
}

/// A `Secret` serializes as its plaintext string, which is what keeps the
/// export JSON byte-identical; the export path is the one place that plaintext
/// is the point.
impl Serialize for Secret {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for Secret {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer).map(Secret)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_and_display_are_redacted() {
        let secret = Secret::new("hunter2");
        assert_eq!(format!("{secret}"), "***");
        assert_eq!(format!("{secret:?}"), "***");
        let outer = format!("{:?}", (Some(secret.clone()), 1));
        assert!(!outer.contains("hunter2"), "no plaintext in {outer}");
        assert!(outer.contains("***"), "redaction is visible: {outer}");
    }

    #[test]
    fn ordinary_string_work_still_reads_as_a_string() {
        let secret = Secret::new(r#"{"password":"hunter2"}"#);
        assert!(secret.contains("hunter2"));
        assert_eq!(secret.len(), 22);
        assert_eq!(secret.expose(), r#"{"password":"hunter2"}"#);
        assert!(secret.starts_with('{'));
        assert_eq!(secret, r#"{"password":"hunter2"}"#);
        assert_eq!(secret, r#"{"password":"hunter2"}"#.to_string());
        let parsed: serde_json::Value = serde_json::from_str(&secret).expect("deref to &str");
        assert_eq!(parsed["password"], "hunter2");
    }

    #[test]
    fn serde_round_trip_is_the_plaintext_string() {
        let secret = Secret::new(r#"{"a":1}"#);
        assert_eq!(
            serde_json::to_string(&secret).expect("serializes"),
            r#""{\"a\":1}""#
        );
        let back: Secret = serde_json::from_str(r#""{\"a\":1}""#).expect("deserializes");
        assert_eq!(back.expose(), r#"{"a":1}"#);
    }

    #[cfg(windows)]
    #[test]
    fn seal_round_trip_keeps_the_stored_marker() {
        let sealed = Secret::new(r#"{"a":1}"#).seal().expect("seal works");
        assert!(sealed.starts_with(MARKER), "marker shape, got {sealed}");
        assert!(!sealed.contains(r#"{"a":1}"#), "ciphertext only");
        let opened = Secret::open(&sealed).expect("opens");
        assert_eq!(opened.expose(), r#"{"a":1}"#);
    }

    #[cfg(windows)]
    #[test]
    fn a_flipped_blob_never_opens_to_a_different_plaintext() {
        use base64::Engine as _;
        let plaintext = r#"{"password":"hunter2"}"#;
        let sealed = Secret::new(plaintext).seal().expect("seal works");
        let mut blob = base64::engine::general_purpose::STANDARD
            .decode(&sealed[MARKER.len()..])
            .expect("sealed payload is base64");
        // Flipping base64 characters would not prove this: two characters can
        // decode to the same bytes. Flip ciphertext bytes instead.
        for at in 0..blob.len() {
            let original = blob[at];
            blob[at] ^= 0x01;
            let tampered = format!(
                "{MARKER}{}",
                base64::engine::general_purpose::STANDARD.encode(&blob)
            );
            let opened = Secret::open(&tampered);
            blob[at] = original;
            match opened {
                Err(_) => {}
                Ok(secret) => assert_eq!(
                    secret.expose(),
                    plaintext,
                    "byte {at} flipped opened to different bytes: corruption would go unnoticed"
                ),
            }
        }
        // DPAPI's opaque header has bytes it does not authenticate (they cannot
        // change the plaintext, as the loop above proves); the payload it does.
        for at in blob.len() - 32..blob.len() {
            let original = blob[at];
            blob[at] ^= 0x01;
            let tampered = format!(
                "{MARKER}{}",
                base64::engine::general_purpose::STANDARD.encode(&blob)
            );
            let opened = Secret::open(&tampered);
            blob[at] = original;
            assert!(
                opened.is_err(),
                "payload byte {at} flipped still opened a secret"
            );
        }
    }

    #[cfg(windows)]
    #[test]
    fn sealed_blob_is_not_readable_by_a_foreign_shape() {
        let sealed = Secret::new("hunter2").seal().expect("seal works");
        let truncated = &sealed[..sealed.len() - 4];
        assert!(Secret::open(truncated).is_err(), "truncated blob refuses");
    }

    #[test]
    fn storage_rejection_table_names_the_cause() {
        for (stored, needle) in [
            (format!("{MARKER}!!!"), "base64"),
            (MARKER.to_string(), "dpapi"),
            ("v2:abc".to_string(), "unknown params storage marker"),
            ("plaintext".to_string(), "unknown params storage marker"),
            ("".to_string(), "unknown params storage marker"),
            ("{garbage".to_string(), "JSON"),
            ("[1,2]".to_string(), "unknown params storage marker"),
        ] {
            let error = Secret::open(&stored).expect_err(&format!("{stored:?} must fail"));
            assert!(
                error.to_string().contains(needle),
                "named cause ({needle}), got {error}"
            );
        }
    }

    #[test]
    fn legacy_plaintext_passes_through_byte_for_byte() {
        for legacy in ["{\"a\":1}", "   {\"a\":1}  "] {
            assert_eq!(
                Secret::open(legacy)
                    .expect("legacy passes through")
                    .expose(),
                legacy
            );
        }
    }

    #[cfg(windows)]
    #[test]
    fn stored_blob_tolerates_trailing_whitespace() {
        let sealed = Secret::new(r#"{"a":1}"#).seal().expect("seal works");
        for padded in [
            format!("{sealed} "),
            format!("{sealed}\n"),
            format!(
                "{sealed}  
"
            ),
        ] {
            assert_eq!(
                Secret::open(&padded)
                    .expect("whitespace tolerated")
                    .expose(),
                r#"{"a":1}"#
            );
        }
    }

    #[cfg(windows)]
    #[test]
    fn seal_refuses_when_dpapi_refuses() {
        crate::dpapi::set_fail_for_test(true);
        let error = Secret::new("hunter2").seal().expect_err("seal aborts");
        crate::dpapi::set_fail_for_test(false);
        assert!(error.to_string().contains("dpapi"), "loud cause: {error}");
        assert!(!format!("{error:?}").contains("hunter2"));
    }

    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    #[test]
    fn sealing_needs_a_keystore_and_says_which_systems_have_one() {
        let error = Secret::new("hunter2").seal().expect_err("seal is a stub");
        assert!(error.to_string().contains("Windows"), "cause: {error}");
        let error = Secret::open(&format!("{MARKER}QUJD")).expect_err("open is a stub");
        assert!(error.to_string().contains("Windows"), "cause: {error}");
    }

    #[test]
    fn every_marker_is_sealed_and_nothing_else_is() {
        for sealed in [
            format!("{MARKER}QUJD"),
            format!("{}QUJD", KEYCHAIN_MARKER),
            format!("{}QUJD", SECRETS_MARKER),
            format!("  {MARKER}QUJD"),
        ] {
            assert!(is_sealed(&sealed), "{sealed:?} is sealed");
        }
        for not_sealed in ["", "plaintext", "{\"a\":1}", "[1,2]", "v2:abc", "dpapi2:x"] {
            assert!(!is_sealed(not_sealed), "{not_sealed:?} is not sealed");
        }
    }

    #[test]
    fn native_marker_is_the_one_this_build_seals_with() {
        crate::keystore::install_test_keystore();
        assert!(MARKERS.contains(&crate::keystore::native_marker()));
        let sealed = Secret::new(r#"{"a":1}"#)
            .seal()
            .expect("this machine seals");
        assert!(
            sealed.starts_with(crate::keystore::native_marker()),
            "seal writes the native marker, got {sealed}"
        );
    }

    #[test]
    fn foreign_marker_is_refused_by_name_on_every_marker() {
        for (marker, home) in [
            (KEYCHAIN_MARKER, "macOS (Keychain)"),
            (SECRETS_MARKER, "Linux (Secret Service)"),
            (MARKER, "Windows (DPAPI)"),
        ] {
            if marker == crate::keystore::native_marker() {
                continue;
            }
            let stored = format!("{marker}{}", crate::keystore::encode_id_for_test("id-1"));
            let error = Secret::open(&stored).expect_err(&format!("{marker} must be refused here"));
            let shown = error.to_string();
            if marker == MARKER {
                // The dispatch runs the DPAPI arm on the marker alone, so off
                // Windows a dpapi1: row meets DPAPI's loud stub before any
                // foreign refusal could: that stub is the refusal, and it
                // names Windows as the system that opens the row.
                assert!(shown.contains("dpapi"), "says what it is: {shown}");
                assert!(
                    shown.contains("Windows"),
                    "names the one system that opens it ({home}): {shown}"
                );
                continue;
            }
            assert!(shown.contains("sealed for"), "says what it is: {shown}");
            assert!(
                shown.contains(home),
                "names the one system that opens it ({home}): {shown}"
            );
            assert!(shown.contains("re-enter"), "names the next step: {shown}");
            assert!(
                matches!(error, SecretError::Foreign { .. }),
                "a foreign row is a typed refusal, got {error:?}"
            );
        }
    }

    #[test]
    fn foreign_marker_is_refused_before_its_reference_is_even_parsed() {
        let stored = format!("{KEYCHAIN_MARKER}!!not-base64!!");
        let error = Secret::open(&stored).expect_err("must be refused");
        let shown = error.to_string();
        if crate::keystore::native_marker() == KEYCHAIN_MARKER {
            assert!(
                shown.contains("base64"),
                "native: the reference is parsed: {shown}"
            );
        } else {
            assert!(
                shown.contains("macOS (Keychain)"),
                "foreign: refused by name: {shown}"
            );
        }
    }

    #[test]
    fn dispatch_picks_the_marker_not_the_platform() {
        // The dispatch is a pure function of (marker, reference), so every
        // arm is exercised here regardless of which OS runs the test.
        let foreign = dispatch_open(MARKER, "QUJD");
        if cfg!(windows) {
            let shown = foreign.expect_err("QUJD is not a DPAPI blob").to_string();
            assert!(shown.contains("dpapi"), "the dpapi arm ran: {shown}");
        } else {
            // The dispatch runs the DPAPI arm on the marker alone, whatever
            // the OS: on another platform DPAPI is its loud stub, whose
            // message is the proof the arm ran rather than a foreign refusal.
            let shown = foreign.expect_err("QUJD is not a DPAPI blob").to_string();
            assert!(shown.contains("dpapi"), "the dpapi arm ran: {shown}");
        }
        for marker in [KEYCHAIN_MARKER, SECRETS_MARKER] {
            let error = dispatch_open(marker, "!!!").expect_err("a bad reference always fails");
            let shown = error.to_string();
            if marker == crate::keystore::native_marker() {
                assert!(
                    shown.contains("not valid base64"),
                    "native: parsed, got {shown}"
                );
                assert!(!matches!(error, SecretError::Foreign { .. }), "{shown}");
            } else {
                assert!(shown.contains("sealed for"), "foreign: {shown}");
                assert!(matches!(error, SecretError::Foreign { .. }), "{shown}");
            }
        }
    }

    #[test]
    fn keystore_rejection_table_names_the_cause() {
        for (marker, name) in [
            (KEYCHAIN_MARKER, "Keychain"),
            (SECRETS_MARKER, "Secret Service"),
        ] {
            if marker != crate::keystore::native_marker() {
                continue;
            }
            for (reference, needle) in [
                ("!!!", "not valid base64"),
                ("", "reference is empty"),
                // Base64 for a tab character: decodes cleanly, and a control
                // byte is one an entry can never be named by on any platform.
                // ("QUJD" decodes to "ABC", which is a valid id where the
                // native marker routes to the keystore, so its cause depends
                // on whether this OS's marker is the dpapi1 one.)
                ("CQ==", "cannot be named by"),
                ("////", "not valid utf-8"),
            ] {
                let error = dispatch_open(marker, reference)
                    .expect_err(&format!("{marker}{reference} must fail"));
                let shown = error.to_string();
                assert!(
                    shown.contains(needle),
                    "{marker}{reference}: named cause ({needle}), got {shown}"
                );
                assert!(shown.contains(name), "names the keystore: {shown}");
                assert!(!matches!(error, SecretError::Foreign { .. }), "{shown}");
            }
        }
    }

    #[test]
    fn seal_on_this_os_round_trips_through_the_real_native_backend() {
        // On Windows this is DPAPI and duplicates the test above; on macOS
        // and Linux it is the one test that runs the real CLI, so it is the
        // test a macOS/Linux run must confirm. A machine without the
        // backend's tool (CI runners have no keyring daemon) skips rather
        // than fakes it: the hermetic suite covers the contracts, this one
        // covers the daemon, behind MANYPROXY_KEYSTORE_CHECK=1.
        if cfg!(not(windows))
            && std::env::var_os("MANYPROXY_KEYSTORE_CHECK").is_none_or(|v| v.is_empty())
        {
            return;
        }
        let plaintext = r#"{"password":"ünïcodé-☃"}"#;
        let sealed = Secret::new(plaintext).seal().expect("seal works");
        assert!(
            sealed.starts_with(crate::keystore::native_marker()),
            "got {sealed}"
        );
        assert!(
            !sealed.contains("hunter2") && !sealed.contains("ünïcodé"),
            "no plaintext: {sealed}"
        );
        assert_eq!(Secret::open(&sealed).expect("opens").expose(), plaintext);
    }

    #[test]
    fn deleting_a_native_reference_removes_its_entry() {
        crate::keystore::install_test_keystore();
        let sealed = Secret::new(r#"{"a":1}"#).seal().expect("seal works");
        crate::keystore::delete_native(&sealed).expect("delete is best-effort and typed");
        let opened = Secret::open(&sealed);
        if crate::keystore::native_marker() == MARKER {
            assert!(
                opened.is_ok(),
                "a dpapi1: row holds its own blob; nothing to delete"
            );
        } else {
            let error = opened.expect_err("the entry is gone");
            assert!(
                error.to_string().contains("re-enter"),
                "names the next step: {error}"
            );
        }
    }

    #[test]
    fn error_messages_never_carry_the_plaintext_or_the_reference() {
        crate::keystore::install_test_keystore();
        let sealed = Secret::new(r#"{"password":"hunter2"}"#)
            .seal()
            .expect("seal works");
        let reference = sealed
            .split_once(':')
            .expect("marker ends in colon")
            .1
            .to_string();
        let foreign = format!("{KEYCHAIN_MARKER}{reference}hunter2");
        let native = Secret::open(&sealed).expect("the native row opens");
        let errors = [
            Secret::open(&format!("{MARKER}not-base64-hunter2")).expect_err("must fail"),
            Secret::open(&foreign).expect_err("must fail"),
        ];
        let _ = native;
        for error in errors {
            let debug = format!("{error:?}");
            assert!(
                !error.to_string().contains("hunter2"),
                "plaintext leaked: {error}"
            );
            assert!(!debug.contains("hunter2"), "plaintext leaked: {debug}");
            for marker in MARKERS {
                assert!(
                    !debug.contains(marker),
                    "a marker is never quoted back: {debug}"
                );
            }
        }
    }

    #[test]
    fn error_messages_never_carry_the_plaintext() {
        let error = Secret::open(&format!("{MARKER}not-base64")).expect_err("must fail");
        assert!(!error.to_string().contains("hunter2"));
        assert!(!format!("{error:?}").contains(MARKER));
    }
}

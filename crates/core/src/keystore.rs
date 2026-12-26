//! The per-OS keystores behind sealing: the macOS Keychain and the Linux
//! Secret Service, each driven through its own CLI.
//! Belongs: the stored form of a keystore reference (`keychain1:`, `secrets1:`)
//! and the one process invocation per OS that stores, reads and deletes it.
//! Not here: DPAPI (`dpapi.rs`), deciding which columns are sealed
//! (`store.rs`), the `Secret` type (`secret.rs`).
//!
//! The row never holds the secret. It holds a reference to a random id, and
//! the secret lives in the user's own keystore: the login keychain on macOS,
//! the session's Secret Service on Linux. That is what makes the format
//! unportable by design, exactly like a `dpapi1:` row.

use crate::secret::SecretError;

pub const KEYCHAIN_MARKER: &str = "keychain1:";
pub const SECRETS_MARKER: &str = "secrets1:";

const SERVICE: &str = "ManyProxy";
const MACOS_TOOL: &str = "security";
const LINUX_TOOL: &str = "secret-tool";

/// `secret-tool store` reads stdin through one 8192-byte buffer and, when a
/// read fills it, prints "password is too long" and carries on with what it
/// has: a longer secret would seal to a truncated one without failing.
const LINUX_SECRET_LIMIT: usize = 8192;

/// The marker this build writes: which keystore `seal_native` talks to.
pub fn native_marker() -> &'static str {
    if cfg!(target_os = "macos") {
        KEYCHAIN_MARKER
    } else if cfg!(target_os = "linux") {
        SECRETS_MARKER
    } else {
        crate::secret::MARKER
    }
}

/// Splits a sealed value into its marker and the payload after it. `None`
/// when the value carries no marker any build knows.
pub fn split_marker(stored: &str) -> Option<(&'static str, &str)> {
    let trimmed = stored.trim_start();
    for marker in [crate::secret::MARKER, KEYCHAIN_MARKER, SECRETS_MARKER] {
        if let Some(rest) = trimmed.strip_prefix(marker) {
            return Some((marker, rest));
        }
    }
    None
}

/// Names the one system that can open a marker, for a row this build cannot.
pub fn marker_home(marker: &str) -> &'static str {
    match marker {
        KEYCHAIN_MARKER => "macOS (Keychain)",
        SECRETS_MARKER => "Linux (Secret Service)",
        _ => "Windows (DPAPI)",
    }
}

/// The id decodes to this, and nothing else: every byte is safe on a command
/// line and inside a keystore attribute, so a tampered row can never make
/// the tool read another argument or another entry's attributes.
fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
}

fn encode_id(id: &str) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD.encode(id)
}

/// Decodes the row's reference into the id the keystore knows. Refuses every
/// shape that is not exactly what `seal_native` writes.
pub fn parse_reference(marker: &str, reference: &str) -> Result<String, SecretError> {
    use base64::Engine as _;
    let home = marker_home(marker);
    let decoded = base64::engine::general_purpose::STANDARD
        .decode(reference.trim())
        .map_err(|_| {
            SecretError::Open(format!(
                "{home} reference is not valid base64 (refusing to guess)"
            ))
        })?;
    let id = String::from_utf8(decoded).map_err(|_| {
        SecretError::Open(format!(
            "{home} reference is not valid utf-8 (refusing to guess)"
        ))
    })?;
    if id.is_empty() {
        return Err(SecretError::Open(format!("{home} reference is empty")));
    }
    if !valid_id(&id) {
        return Err(SecretError::Open(format!(
            "{home} reference has characters a keystore entry cannot be named by (refusing to guess)"
        )));
    }
    Ok(id)
}

#[cfg(test)]
pub(crate) fn encode_id_for_test(id: &str) -> String {
    encode_id(id)
}

/// One keystore entry: the whole secret is stored under a random id. The real
/// implementations run one CLI per call; the tests hand in memory.
pub(crate) trait Keystore {
    fn store(&mut self, id: &str, secret: &[u8]) -> Result<(), String>;
    fn read(&mut self, id: &str) -> Result<Option<Vec<u8>>, String>;
    fn delete(&mut self, id: &str) -> Result<(), String>;
}

fn seal_via(
    marker: &'static str,
    plaintext: &[u8],
    keystore: &mut dyn Keystore,
) -> Result<String, SecretError> {
    use base64::Engine as _;
    let home = marker_home(marker);
    if marker == SECRETS_MARKER && plaintext.len() >= LINUX_SECRET_LIMIT {
        return Err(SecretError::Seal(format!(
            "{home} seal failed: the secret is {} bytes, more than secret-tool reads from stdin ({}), so it would store a truncated copy; nothing was stored",
            plaintext.len(),
            LINUX_SECRET_LIMIT
        )));
    }
    let mut id_bytes = [0u8; 18];
    getrandom::fill(&mut id_bytes).map_err(|error| {
        SecretError::Seal(format!(
            "{home} seal failed: the system refused to supply randomness ({error}); nothing was stored"
        ))
    })?;
    let id = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(id_bytes);
    keystore
        .store(&id, plaintext)
        .map_err(|error| SecretError::Seal(format!("{home} seal failed: {error}")))?;
    Ok(format!("{marker}{}", encode_id(&id)))
}

fn open_via(stored: &str, keystore: &mut dyn Keystore) -> Result<Vec<u8>, SecretError> {
    let (marker, reference) = split_marker(stored).ok_or_else(|| {
        SecretError::Open("unknown params storage marker (refusing to guess)".to_string())
    })?;
    let home = marker_home(marker);
    let id = parse_reference(marker, reference)?;
    match keystore.read(&id) {
        Ok(Some(secret)) => Ok(secret),
        Ok(None) => Err(SecretError::Open(format!(
            "{home} no longer holds this secret (its entry was deleted, or this library file was copied from another user); re-enter the secret"
        ))),
        Err(error) => Err(SecretError::Open(format!("{home} open failed: {error}"))),
    }
}

fn delete_via(stored: &str, keystore: &mut dyn Keystore) -> Result<(), SecretError> {
    let (marker, reference) = split_marker(stored).ok_or_else(|| {
        SecretError::Open("unknown params storage marker (refusing to guess)".to_string())
    })?;
    let home = marker_home(marker);
    let id = parse_reference(marker, reference)?;
    keystore
        .delete(&id)
        .map_err(|error| SecretError::Open(format!("{home} delete failed: {error}")))
}

/// The row is sealed for another system. The message names that system and
/// the way out; the reference is never handed to this system's keystore.
fn foreign_marker_error(marker: &str) -> SecretError {
    SecretError::Foreign(format!(
        "sealed for {} and cannot be opened here; copy the library file to that system or re-enter the secret",
        marker_home(marker)
    ))
}

fn backend(marker: &str) -> Box<dyn Keystore> {
    // The test keystore is process-global once installed, never a fallback:
    // production builds do not compile it, and a test binary that never
    // asks for it still exercises the real backend or fails loudly.
    #[cfg(any(test, feature = "test-support"))]
    if test_keystore_installed() {
        return Box::new(ProcessKeystore);
    }
    match marker {
        KEYCHAIN_MARKER => Box::new(MacosKeychain),
        // Only a Linux build ever reaches these two: `open_native` refuses a
        // foreign marker first, and `seal_native` writes `native_marker()`.
        SECRETS_MARKER => Box::new(LinuxSecretService),
        _ => Box::new(NoKeystore),
    }
}

#[cfg(any(test, feature = "test-support"))]
static TEST_KEYSTORE_INSTALLED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

#[cfg(any(test, feature = "test-support"))]
fn test_keystore_installed() -> bool {
    TEST_KEYSTORE_INSTALLED.load(std::sync::atomic::Ordering::Acquire)
}

#[cfg(any(test, feature = "test-support"))]
fn mark_test_keystore_installed() {
    TEST_KEYSTORE_INSTALLED.store(true, std::sync::atomic::Ordering::Release);
}

#[cfg(any(test, feature = "test-support"))]
static PROCESS_KEYSTORE: std::sync::LazyLock<
    std::sync::Mutex<std::collections::HashMap<String, Vec<u8>>>,
> = std::sync::LazyLock::new(|| std::sync::Mutex::new(std::collections::HashMap::new()));

/// Routes every `seal_native`/`open_native`/`delete_native` call of this
/// process to an in-memory keystore, for tests. Process-global, because
/// commits also run on threads other than the one that opened the store
/// (subscription refresh, the engine), and the first, thread-local seam
/// missed them: 35 Linux failures were exactly that leak. nextest runs each
/// test in its own process, so entries do not bleed between tests. Ids are
/// 128 random bits from `seal_via`, so entries never collide and nothing is
/// cleared: a test that seals and opens its own rows round-trips through
/// the same map, as in one real keystore. A production build compiles none
/// of this.
#[cfg(any(test, feature = "test-support"))]
pub fn install_test_keystore() {
    mark_test_keystore_installed();
}

#[cfg(any(test, feature = "test-support"))]
struct ProcessKeystore;

#[cfg(any(test, feature = "test-support"))]
impl Keystore for ProcessKeystore {
    fn store(&mut self, id: &str, secret: &[u8]) -> Result<(), String> {
        let mut map = PROCESS_KEYSTORE
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        map.insert(id.to_owned(), secret.to_vec());
        eprintln!(
            "seam-store: thread={:?} id={id} len={} total={}",
            std::thread::current().name().unwrap_or("?"),
            secret.len(),
            map.len()
        );
        Ok(())
    }

    fn read(&mut self, id: &str) -> Result<Option<Vec<u8>>, String> {
        let map = PROCESS_KEYSTORE
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let hit = map.get(id).cloned();
        eprintln!(
            "seam-read: thread={:?} id={id} hit={}",
            std::thread::current().name().unwrap_or("?"),
            hit.is_some()
        );
        Ok(hit)
    }

    fn delete(&mut self, id: &str) -> Result<(), String> {
        let mut map = PROCESS_KEYSTORE
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        map.remove(id);
        Ok(())
    }
}

/// Stores `plaintext` in this OS's keystore and returns the row value:
/// `<marker><base64 id>`, never the secret.
pub(crate) fn seal_native(plaintext: &[u8]) -> Result<String, SecretError> {
    seal_via(native_marker(), plaintext, &mut *backend(native_marker()))
}

/// Reads the secret a stored value points at. A value sealed for another
/// system is refused by name; it is never handed to this system's keystore.
pub(crate) fn open_native(stored: &str) -> Result<Vec<u8>, SecretError> {
    let Some((marker, _)) = split_marker(stored) else {
        return Err(SecretError::Open(
            "unknown params storage marker (refusing to guess)".to_string(),
        ));
    };
    if marker != native_marker() {
        return Err(foreign_marker_error(marker));
    }
    open_via(stored, &mut *backend(marker))
}

/// Removes the keystore entry a stored value points at, when it points at
/// one: a `dpapi1:` row carries its own blob and a foreign row names no
/// entry here, so both are a no-op rather than an error.
pub(crate) fn delete_native(stored: &str) -> Result<(), SecretError> {
    let Some((marker, _)) = split_marker(stored) else {
        return Ok(());
    };
    if marker != native_marker() || marker == crate::secret::MARKER {
        return Ok(());
    }
    delete_via(stored, &mut *backend(marker))
}

thread_local! {
    static DELETES_FOR_TEST: std::cell::RefCell<Option<Vec<String>>> =
        const { std::cell::RefCell::new(None) };
}

/// Records, instead of running, every deletion the store asks for, so the
/// call sites are testable on a system that has no keystore. Returns what
/// was recorded.
#[cfg(test)]
pub(crate) fn record_deletes_for_test<T>(run: impl FnOnce() -> T) -> (T, Vec<String>) {
    DELETES_FOR_TEST.with(|slot| *slot.borrow_mut() = Some(Vec::new()));
    let out = run();
    let recorded = DELETES_FOR_TEST
        .with(|slot| std::mem::take(&mut *slot.borrow_mut()))
        .unwrap_or_default();
    (out, recorded)
}

/// The one deletion entry point the store uses. A plaintext or legacy value
/// names no entry; a `dpapi1:` row carries its own; a foreign row names none
/// here. A recording test replaces the real call so no keystore is touched.
pub(crate) fn forget(stored: &str) {
    let recorded = DELETES_FOR_TEST.with(|slot| {
        let mut slot = slot.borrow_mut();
        match slot.as_mut() {
            Some(log) => {
                log.push(stored.to_string());
                true
            }
            None => false,
        }
    });
    if !recorded {
        if let Err(error) = delete_native(stored) {
            eprintln!("keystore entry left behind ({error})");
        }
    }
}

/// A marker this build has no keystore for. It is only ever asked after a
/// foreign-marker check has already refused, so reaching it is a bug.
struct NoKeystore;

impl Keystore for NoKeystore {
    fn store(&mut self, _id: &str, _secret: &[u8]) -> Result<(), String> {
        Err("this system has no keystore for that marker".to_string())
    }

    fn read(&mut self, _id: &str) -> Result<Option<Vec<u8>>, String> {
        Err("this system has no keystore for that marker".to_string())
    }

    fn delete(&mut self, _id: &str) -> Result<(), String> {
        Err("this system has no keystore for that marker".to_string())
    }
}

/// What one CLI invocation can come back with. Both failures keep the
/// child's own words so the user sees the keystore's reason.
enum CliOutcome {
    Ok(Vec<u8>),
    /// The program itself is not installed.
    ToolMissing,
    /// The tool ran and said the entry is not there.
    EntryMissing,
    Failed(String),
}

/// Names the variant and nothing else: `Ok` holds the secret, so a derived
/// `Debug` would print it in every failing assertion.
impl std::fmt::Debug for CliOutcome {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            CliOutcome::Ok(_) => "Ok(<secret>)",
            CliOutcome::ToolMissing => "ToolMissing",
            CliOutcome::EntryMissing => "EntryMissing",
            CliOutcome::Failed(reason) => return write!(f, "Failed({reason:?})"),
        })
    }
}

impl CliOutcome {
    fn message(&self, tool: &str, action: &str) -> String {
        match self {
            CliOutcome::Ok(_) => String::new(),
            CliOutcome::ToolMissing => {
                let package = if tool == LINUX_TOOL {
                    "libsecret-tools on Debian/Ubuntu, libsecret on Arch/Fedora"
                } else {
                    "it ships with macOS"
                };
                format!(
                    "{tool} is not installed, so the secret could not be {action}; install it ({package})"
                )
            }
            CliOutcome::EntryMissing => {
                format!("{tool} reports no such entry, so the secret could not be {action}")
            }
            CliOutcome::Failed(reason) => {
                format!("{tool} could not {action} the secret ({reason})")
            }
        }
    }
}

/// Runs one CLI call with `stdin` as its whole input. Returns the child's
/// stdout on success; on a non-zero exit, `stderr_to_outcome` reads the
/// child's own words and decides between "entry missing" and "failed".
fn run_cli<F>(program: &str, args: &[&str], stdin: &[u8], stderr_to_outcome: F) -> CliOutcome
where
    F: FnOnce(&str) -> Option<CliOutcome>,
{
    use std::io::Write as _;
    use std::process::Stdio;

    let mut command = std::process::Command::new(program);
    command
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    crate::spawn_hidden(&mut command);
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return CliOutcome::ToolMissing
        }
        Err(error) => return CliOutcome::Failed(format!("could not start ({error})")),
    };
    // The child reads stdin to EOF before it answers, so everything is
    // written before waiting: a secret larger than the pipe buffer would
    // otherwise deadlock inside `wait_with_output`.
    let written = child
        .stdin
        .take()
        .map(|mut pipe| pipe.write_all(stdin).and_then(|()| pipe.flush()));
    let output = match child.wait_with_output() {
        Ok(output) => output,
        Err(error) => return CliOutcome::Failed(format!("did not finish ({error})")),
    };
    if let Some(Err(error)) = written {
        // A tool that exits before reading all of stdin closes the pipe
        // early; its exit status below says whether that was a failure.
        if error.kind() != std::io::ErrorKind::BrokenPipe {
            return CliOutcome::Failed(format!("could not write to it ({error})"));
        }
    }
    if output.status.success() {
        return CliOutcome::Ok(output.stdout);
    }
    let words = String::from_utf8_lossy(&output.stderr).trim().to_string();
    stderr_to_outcome(&words).unwrap_or(CliOutcome::Failed(if words.is_empty() {
        format!("exit {}", output.status)
    } else {
        words
    }))
}

struct MacosKeychain;

impl MacosKeychain {
    /// `-X` is the one non-interactive store channel that carries bytes:
    /// `-w` with no value prompts twice on the tty, and a GUI child has none.
    fn store_args(id: &str, secret: &[u8]) -> Vec<String> {
        let mut hex = String::with_capacity(secret.len() * 2);
        for byte in secret {
            use std::fmt::Write as _;
            let _ = write!(hex, "{byte:02x}");
        }
        [
            "add-generic-password",
            "-U",
            "-s",
            SERVICE,
            "-a",
            id,
            "-X",
            &hex,
        ]
        .into_iter()
        .map(str::to_string)
        .collect()
    }

    fn read_args(id: &str) -> Vec<String> {
        ["find-generic-password", "-s", SERVICE, "-a", id, "-w"]
            .into_iter()
            .map(str::to_string)
            .collect()
    }

    fn delete_args(id: &str) -> Vec<String> {
        ["delete-generic-password", "-s", SERVICE, "-a", id]
            .into_iter()
            .map(str::to_string)
            .collect()
    }

    /// `find-generic-password -w` writes the password then exactly one
    /// newline, piped or not. The sealed value is JSON or a URL and never
    /// ends in one. It prints hex instead when any byte is non-printable, and
    /// the two cannot be told apart later; a sealed value never reads as bare
    /// hex, so a hex answer is refused rather than handed back as the secret.
    fn decode(mut stdout: Vec<u8>) -> Result<Vec<u8>, String> {
        if stdout.last() == Some(&b'\n') {
            stdout.pop();
        }
        let is_hex = stdout.len() >= 2
            && stdout.len().is_multiple_of(2)
            && stdout.iter().all(|byte| byte.is_ascii_hexdigit());
        if is_hex {
            return Err(
                "the Keychain handed the secret back hex-encoded, so it holds bytes it does not treat as printable; re-enter the secret (it did not survive being stored)"
                    .to_string(),
            );
        }
        Ok(stdout)
    }

    /// `security` says "could not be found" and exits 44 for a missing entry.
    fn stderr_to_outcome(words: &str) -> Option<CliOutcome> {
        (words.contains("could not be found") || words.contains("SecKeychainSearchCopyNext"))
            .then_some(CliOutcome::EntryMissing)
    }
}

impl Keystore for MacosKeychain {
    fn store(&mut self, id: &str, secret: &[u8]) -> Result<(), String> {
        let args = Self::store_args(id, secret);
        let args = args.iter().map(String::as_str).collect::<Vec<_>>();
        match run_cli(MACOS_TOOL, &args, &[], Self::stderr_to_outcome) {
            CliOutcome::Ok(_) => Ok(()),
            outcome => Err(outcome.message(MACOS_TOOL, "store")),
        }
    }

    fn read(&mut self, id: &str) -> Result<Option<Vec<u8>>, String> {
        let args = Self::read_args(id);
        let args = args.iter().map(String::as_str).collect::<Vec<_>>();
        match run_cli(MACOS_TOOL, &args, &[], Self::stderr_to_outcome) {
            CliOutcome::Ok(stdout) => Self::decode(stdout).map(Some),
            CliOutcome::EntryMissing => Ok(None),
            outcome => Err(outcome.message(MACOS_TOOL, "read")),
        }
    }

    fn delete(&mut self, id: &str) -> Result<(), String> {
        let args = Self::delete_args(id);
        let args = args.iter().map(String::as_str).collect::<Vec<_>>();
        match run_cli(MACOS_TOOL, &args, &[], Self::stderr_to_outcome) {
            // An entry that is already gone is the outcome deletion wants.
            CliOutcome::Ok(_) | CliOutcome::EntryMissing => Ok(()),
            outcome => Err(outcome.message(MACOS_TOOL, "delete")),
        }
    }
}

struct LinuxSecretService;

impl LinuxSecretService {
    fn store_args(id: &str) -> Vec<String> {
        [
            "store",
            &format!("--label={SERVICE}"),
            "service",
            SERVICE,
            "id",
            id,
        ]
        .into_iter()
        .map(str::to_string)
        .collect()
    }

    fn read_args(id: &str) -> Vec<String> {
        ["lookup", "service", SERVICE, "id", id]
            .into_iter()
            .map(str::to_string)
            .collect()
    }

    fn delete_args(id: &str) -> Vec<String> {
        ["clear", "service", SERVICE, "id", id]
            .into_iter()
            .map(str::to_string)
            .collect()
    }

    /// `secret-tool lookup` exits 1 with nothing on stderr for a missing
    /// entry; every real failure (locked keyring, no service) leaves words.
    fn stderr_to_outcome(words: &str) -> Option<CliOutcome> {
        (words.is_empty()
            || words.contains("No such secret item")
            || words.contains("does not exist"))
        .then_some(CliOutcome::EntryMissing)
    }
}

impl Keystore for LinuxSecretService {
    fn store(&mut self, id: &str, secret: &[u8]) -> Result<(), String> {
        let args = Self::store_args(id);
        let args = args.iter().map(String::as_str).collect::<Vec<_>>();
        match run_cli(LINUX_TOOL, &args, secret, Self::stderr_to_outcome) {
            CliOutcome::Ok(_) => Ok(()),
            outcome => Err(outcome.message(LINUX_TOOL, "store")),
        }
    }

    fn read(&mut self, id: &str) -> Result<Option<Vec<u8>>, String> {
        let args = Self::read_args(id);
        let args = args.iter().map(String::as_str).collect::<Vec<_>>();
        // Stdout is raw and carries no newline when piped, so an empty one
        // is an empty secret: that is reported, never passed for the value.
        match run_cli(LINUX_TOOL, &args, &[], Self::stderr_to_outcome) {
            CliOutcome::Ok(stdout) if stdout.is_empty() => Ok(None),
            CliOutcome::Ok(stdout) => Ok(Some(stdout)),
            CliOutcome::EntryMissing => Ok(None),
            outcome => Err(outcome.message(LINUX_TOOL, "read")),
        }
    }

    fn delete(&mut self, id: &str) -> Result<(), String> {
        let args = Self::delete_args(id);
        let args = args.iter().map(String::as_str).collect::<Vec<_>>();
        match run_cli(LINUX_TOOL, &args, &[], Self::stderr_to_outcome) {
            CliOutcome::Ok(_) | CliOutcome::EntryMissing => Ok(()),
            outcome => Err(outcome.message(LINUX_TOOL, "delete")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct MockKeystore {
        entries: Vec<(String, Vec<u8>)>,
        deleted: Vec<String>,
        refuse: bool,
    }

    impl MockKeystore {
        fn stored(&self, id: &str) -> Option<&[u8]> {
            self.entries
                .iter()
                .find(|(key, _)| key == id)
                .map(|(_, secret)| secret.as_slice())
        }
    }

    impl Keystore for MockKeystore {
        fn store(&mut self, id: &str, secret: &[u8]) -> Result<(), String> {
            if self.refuse {
                return Err("mock refuses".to_string());
            }
            self.entries.push((id.to_string(), secret.to_vec()));
            Ok(())
        }

        fn read(&mut self, id: &str) -> Result<Option<Vec<u8>>, String> {
            Ok(self.stored(id).map(<[u8]>::to_vec))
        }

        fn delete(&mut self, id: &str) -> Result<(), String> {
            self.deleted.push(id.to_string());
            self.entries.retain(|(key, _)| key != id);
            Ok(())
        }
    }

    const PLAINTEXT: &[u8] = br#"{"server":"198.51.100.9","password":"hunter2"}"#;

    #[test]
    fn keychain_envelope_round_trips_through_the_mock() {
        let mut keystore = MockKeystore::default();
        let sealed = seal_via(KEYCHAIN_MARKER, PLAINTEXT, &mut keystore).expect("seals");
        assert!(
            sealed.starts_with(KEYCHAIN_MARKER),
            "marker shape, got {sealed}"
        );
        assert!(
            !sealed.contains("hunter2") && !sealed.contains("198.51.100.9"),
            "the row carries the reference, never the secret: {sealed}"
        );
        let [(id, stored_secret)] = keystore.entries.as_slice() else {
            panic!("exactly one entry per seal, got {:?}", keystore.entries);
        };
        assert_eq!(
            stored_secret, PLAINTEXT,
            "the keystore holds the secret verbatim"
        );
        assert!(valid_id(id), "the id is in the reference alphabet: {id}");
        assert_eq!(sealed, format!("{KEYCHAIN_MARKER}{}", encode_id(id)));
        assert_eq!(open_via(&sealed, &mut keystore).expect("opens"), PLAINTEXT);
    }

    #[test]
    fn secret_service_envelope_round_trips_through_the_mock() {
        let mut keystore = MockKeystore::default();
        let sealed = seal_via(SECRETS_MARKER, PLAINTEXT, &mut keystore).expect("seals");
        assert!(
            sealed.starts_with(SECRETS_MARKER),
            "marker shape, got {sealed}"
        );
        assert!(!sealed.contains("hunter2"), "never the secret: {sealed}");
        assert_eq!(open_via(&sealed, &mut keystore).expect("opens"), PLAINTEXT);
    }

    #[test]
    fn every_seal_gets_a_fresh_id() {
        let mut keystore = MockKeystore::default();
        let first = seal_via(KEYCHAIN_MARKER, PLAINTEXT, &mut keystore).expect("seals");
        let second = seal_via(KEYCHAIN_MARKER, PLAINTEXT, &mut keystore).expect("seals");
        assert_ne!(first, second, "two seals of one secret are two entries");
        assert_eq!(keystore.entries.len(), 2);
    }

    #[test]
    fn linux_refuses_a_secret_secret_tool_would_truncate() {
        let mut keystore = MockKeystore::default();
        let too_long = vec![b'x'; LINUX_SECRET_LIMIT];
        let error = seal_via(SECRETS_MARKER, &too_long, &mut keystore)
            .expect_err("must refuse, not truncate");
        let shown = error.to_string();
        assert!(shown.contains("8192"), "names the limit: {shown}");
        assert!(
            shown.contains("truncated"),
            "names what would have happened: {shown}"
        );
        assert!(keystore.entries.is_empty(), "nothing was stored");
        let fits = vec![b'x'; LINUX_SECRET_LIMIT - 1];
        assert!(
            seal_via(SECRETS_MARKER, &fits, &mut keystore).is_ok(),
            "the last byte that fits is accepted"
        );
    }

    #[test]
    fn keychain_has_no_size_limit() {
        let mut keystore = MockKeystore::default();
        let large = vec![b'x'; LINUX_SECRET_LIMIT * 4];
        assert!(
            seal_via(KEYCHAIN_MARKER, &large, &mut keystore).is_ok(),
            "the limit is secret-tool's, not the Keychain's"
        );
    }

    #[test]
    fn seal_aborts_loudly_when_the_keystore_refuses() {
        let mut keystore = MockKeystore {
            refuse: true,
            ..Default::default()
        };
        let error = seal_via(SECRETS_MARKER, PLAINTEXT, &mut keystore).expect_err("refuses");
        let shown = error.to_string();
        assert!(
            shown.contains("Secret Service"),
            "names the keystore: {shown}"
        );
        assert!(shown.contains("mock refuses"), "carries the cause: {shown}");
        assert!(!shown.contains("hunter2"), "never the plaintext: {shown}");
        assert!(keystore.entries.is_empty(), "nothing was stored");
        assert!(
            matches!(error, SecretError::Seal(_)),
            "a seal failure is Seal, got {error:?}"
        );
    }

    #[test]
    fn reference_rejection_table_names_the_cause() {
        let mut keystore = MockKeystore::default();
        let bad_id = encode_id("not allowed; rm -rf /");
        for (stored, needle) in [
            (
                format!("{KEYCHAIN_MARKER}!!!"),
                "macOS (Keychain) reference is not valid base64",
            ),
            (
                KEYCHAIN_MARKER.to_string(),
                "macOS (Keychain) reference is empty",
            ),
            (
                SECRETS_MARKER.to_string(),
                "Linux (Secret Service) reference is empty",
            ),
            (format!("{KEYCHAIN_MARKER}{bad_id}"), "cannot be named by"),
            (format!("{SECRETS_MARKER}{bad_id}"), "cannot be named by"),
            (
                format!("{KEYCHAIN_MARKER}{}", encode_id(&"x".repeat(65))),
                "cannot be named by",
            ),
            (
                format!("{SECRETS_MARKER}{}", encode_id("")),
                "Linux (Secret Service) reference is empty",
            ),
        ] {
            let error =
                open_via(&stored, &mut keystore).expect_err(&format!("{stored:?} must fail"));
            let shown = error.to_string();
            assert!(
                shown.contains(needle),
                "named cause ({needle}), got {shown}"
            );
            assert!(
                shown.contains("refusing to guess") || shown.contains("is empty"),
                "the message says it refused, got {shown}"
            );
            assert!(
                matches!(error, SecretError::Open(_)),
                "an open failure is Open, got {error:?}"
            );
        }
        let not_utf8 = format!(
            "{KEYCHAIN_MARKER}{}",
            base64::Engine::encode(&base64::engine::general_purpose::STANDARD, [0xff, 0xfe])
        );
        let error = open_via(&not_utf8, &mut keystore).expect_err("not utf-8 must fail");
        assert!(error.to_string().contains("not valid utf-8"), "got {error}");
        assert!(
            keystore.entries.is_empty(),
            "a bad reference never reaches the keystore"
        );
    }

    #[test]
    fn reference_with_surrounding_whitespace_still_opens() {
        let mut keystore = MockKeystore::default();
        let sealed = seal_via(KEYCHAIN_MARKER, PLAINTEXT, &mut keystore).expect("seals");
        for padded in [
            format!("  {sealed}  "),
            format!("{sealed}\n"),
            format!(" {sealed}"),
        ] {
            assert_eq!(
                open_via(&padded, &mut keystore).expect("padded reference opens"),
                PLAINTEXT
            );
        }
    }

    #[test]
    fn a_tampered_reference_never_opens_a_different_secret() {
        let mut keystore = MockKeystore::default();
        let sealed = seal_via(KEYCHAIN_MARKER, PLAINTEXT, &mut keystore).expect("seals");
        seal_via(KEYCHAIN_MARKER, b"the neighbour's secret", &mut keystore).expect("seals");
        let reference = &sealed[KEYCHAIN_MARKER.len()..];
        for at in 0..reference.len() {
            for letter in ['A', 'z', '0', '-', '_', '='] {
                let mut neighbor = reference.to_string();
                neighbor.replace_range(at..at + 1, &letter.to_string());
                let candidate = format!("{KEYCHAIN_MARKER}{neighbor}");
                match open_via(&candidate, &mut keystore) {
                    Err(_) => {}
                    Ok(secret) => assert_eq!(
                        secret, PLAINTEXT,
                        "reference byte {at} -> {letter} opened a different secret"
                    ),
                }
            }
        }
    }

    #[test]
    fn open_of_a_missing_entry_names_the_next_step() {
        let mut keystore = MockKeystore::default();
        let sealed = seal_via(SECRETS_MARKER, PLAINTEXT, &mut keystore).expect("seals");
        keystore.entries.clear();
        let error = open_via(&sealed, &mut keystore).expect_err("entry is gone");
        let shown = error.to_string();
        assert!(
            shown.contains("no longer holds"),
            "names the cause: {shown}"
        );
        assert!(shown.contains("re-enter"), "names the next step: {shown}");
        assert!(!shown.contains("hunter2"), "never the plaintext: {shown}");
    }

    #[test]
    fn delete_removes_the_entry_the_reference_names() {
        let mut keystore = MockKeystore::default();
        let sealed = seal_via(KEYCHAIN_MARKER, PLAINTEXT, &mut keystore).expect("seals");
        let id =
            parse_reference(KEYCHAIN_MARKER, &sealed[KEYCHAIN_MARKER.len()..]).expect("parses");
        delete_via(&sealed, &mut keystore).expect("deletes");
        assert_eq!(
            keystore.deleted,
            vec![id.clone()],
            "the keystore was asked for that id"
        );
        assert!(keystore.stored(&id).is_none(), "the entry is gone");
        assert!(
            open_via(&sealed, &mut keystore).is_err(),
            "a deleted reference no longer opens"
        );
    }

    #[test]
    fn delete_of_a_bad_reference_touches_nothing() {
        let mut keystore = MockKeystore::default();
        for stored in [
            format!("{KEYCHAIN_MARKER}!!!"),
            KEYCHAIN_MARKER.to_string(),
            format!("{KEYCHAIN_MARKER}{}", encode_id("bad id")),
        ] {
            assert!(
                delete_via(&stored, &mut keystore).is_err(),
                "{stored:?} must refuse, not delete"
            );
        }
        assert!(keystore.deleted.is_empty(), "nothing was deleted");
    }

    #[test]
    fn delete_native_touches_nothing_for_plaintext_dpapi_or_a_foreign_marker() {
        let native_dpapi = format!("{}QUJD", crate::secret::MARKER);
        for stored in [
            "plaintext",
            "{\"a\":1}",
            crate::secret::MARKER,
            native_dpapi.as_str(),
            KEYCHAIN_MARKER,
            SECRETS_MARKER,
        ] {
            delete_native(stored).expect("nothing here to delete");
        }
    }

    #[test]
    fn split_marker_knows_every_marker_and_nothing_else() {
        assert_eq!(
            split_marker("dpapi1:QUJD"),
            Some((crate::secret::MARKER, "QUJD"))
        );
        assert_eq!(
            split_marker("  keychain1:abc "),
            Some((KEYCHAIN_MARKER, "abc "))
        );
        assert_eq!(split_marker("secrets1:abc"), Some((SECRETS_MARKER, "abc")));
        for not_sealed in [
            "",
            "plaintext",
            "{\"a\":1}",
            "dpapi2:x",
            "keychain2:x",
            "xkeychain1:a",
        ] {
            assert_eq!(
                split_marker(not_sealed),
                None,
                "{not_sealed:?} is not sealed"
            );
        }
    }

    #[test]
    fn every_marker_names_the_one_system_that_opens_it() {
        assert_eq!(marker_home(crate::secret::MARKER), "Windows (DPAPI)");
        assert_eq!(marker_home(KEYCHAIN_MARKER), "macOS (Keychain)");
        assert_eq!(marker_home(SECRETS_MARKER), "Linux (Secret Service)");
    }

    #[test]
    fn native_marker_matches_the_platform() {
        let expected = if cfg!(target_os = "macos") {
            KEYCHAIN_MARKER
        } else if cfg!(target_os = "linux") {
            SECRETS_MARKER
        } else {
            crate::secret::MARKER
        };
        assert_eq!(native_marker(), expected);
    }

    #[test]
    fn macos_invocation_is_the_shipped_security_cli() {
        // `{"a":1}` is 7 bytes 7b 22 61 22 3a 31 7d.
        assert_eq!(
            MacosKeychain::store_args("id-1", br#"{"a":1}"#).join(" "),
            "add-generic-password -U -s ManyProxy -a id-1 -X 7b2261223a317d"
        );
        assert_eq!(
            MacosKeychain::read_args("id-1").join(" "),
            "find-generic-password -s ManyProxy -a id-1 -w"
        );
        assert_eq!(
            MacosKeychain::delete_args("id-1").join(" "),
            "delete-generic-password -s ManyProxy -a id-1"
        );
    }

    #[test]
    fn linux_invocation_is_the_documented_secret_tool_cli() {
        assert_eq!(
            LinuxSecretService::store_args("id-1").join(" "),
            "store --label=ManyProxy service ManyProxy id id-1"
        );
        assert_eq!(
            LinuxSecretService::read_args("id-1").join(" "),
            "lookup service ManyProxy id id-1"
        );
        assert_eq!(
            LinuxSecretService::delete_args("id-1").join(" "),
            "clear service ManyProxy id id-1"
        );
    }

    #[test]
    fn keychain_read_strips_the_one_trailing_newline_and_nothing_else() {
        assert_eq!(
            MacosKeychain::decode(b"hunter2\n".to_vec()),
            Ok(b"hunter2".to_vec())
        );
        assert_eq!(
            MacosKeychain::decode(b"hunter2".to_vec()),
            Ok(b"hunter2".to_vec())
        );
        assert_eq!(
            MacosKeychain::decode(b"\"a\\n\"\n".to_vec()),
            Ok(b"\"a\\n\"".to_vec())
        );
        assert_eq!(
            MacosKeychain::decode(b"\"a\\n\"".to_vec()),
            Ok(b"\"a\\n\"".to_vec())
        );
    }

    #[test]
    fn keychain_read_refuses_a_hex_answer_rather_than_guessing() {
        let error =
            MacosKeychain::decode(b"7b22613a317d\n".to_vec()).expect_err("hex is not the secret");
        assert!(error.contains("re-enter"), "names the next step: {error}");
        assert_eq!(
            MacosKeychain::decode(b"12345\n".to_vec()),
            Ok(b"12345".to_vec()),
            "odd length cannot be hex, so it is the text"
        );
        assert_eq!(
            MacosKeychain::decode(br#"{"a":1}"#.to_vec()),
            Ok(br#"{"a":1}"#.to_vec()),
            "a real sealed value is never mistaken for hex"
        );
    }

    #[test]
    fn keychain_stderr_tells_a_missing_entry_from_a_failure() {
        assert!(matches!(
            MacosKeychain::stderr_to_outcome("security: SecKeychainSearchCopyNext: The specified item could not be found in the keychain."),
            Some(CliOutcome::EntryMissing)
        ));
        assert!(
            MacosKeychain::stderr_to_outcome(
                "User interaction is not allowed. Device may be locked."
            )
            .is_none(),
            "a locked keychain is a failure, not a missing entry"
        );
    }

    #[test]
    fn linux_stderr_tells_a_missing_entry_from_a_failure() {
        assert!(matches!(
            LinuxSecretService::stderr_to_outcome(""),
            Some(CliOutcome::EntryMissing)
        ));
        assert!(
            LinuxSecretService::stderr_to_outcome("secret-tool: Cannot get secret service")
                .is_none(),
            "no service is a failure, not a missing entry"
        );
    }

    #[test]
    fn a_missing_tool_names_the_tool_and_the_package() {
        let linux = CliOutcome::ToolMissing.message(LINUX_TOOL, "stored");
        assert!(
            linux.contains("secret-tool is not installed"),
            "names the tool: {linux}"
        );
        assert!(
            linux.contains("libsecret-tools"),
            "names the package: {linux}"
        );
        assert!(linux.contains("libsecret"), "names the package: {linux}");
        let mac = CliOutcome::ToolMissing.message(MACOS_TOOL, "stored");
        assert!(
            mac.contains("security is not installed"),
            "names the tool: {mac}"
        );
        let failed = CliOutcome::Failed("exit 1".to_string()).message(MACOS_TOOL, "read");
        assert!(
            failed.contains("could not read"),
            "names the action: {failed}"
        );
        assert!(failed.contains("exit 1"), "carries the cause: {failed}");
    }

    #[test]
    fn outcome_messages_never_carry_a_reason_twice() {
        let sealed =
            seal_via(KEYCHAIN_MARKER, PLAINTEXT, &mut MockKeystore::default()).expect("seals");
        let error = open_via(&sealed, &mut MockKeystore::default()).expect_err("mock is empty");
        assert_eq!(
            error.to_string().matches("Keychain").count(),
            1,
            "one name for one thing: {error}"
        );
    }

    #[test]
    fn run_cli_reports_a_missing_program_as_tool_missing() {
        let outcome = run_cli("manyproxy-no-such-tool-7f3a", &[], &[], |_| None);
        assert!(
            matches!(outcome, CliOutcome::ToolMissing),
            "a missing program is ToolMissing, got {outcome:?}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn run_cli_feeds_stdin_to_the_child_and_returns_its_stdout() {
        let CliOutcome::Ok(output) = run_cli("cat", &[], PLAINTEXT, |_| None) else {
            panic!("child runs");
        };
        assert_eq!(output, PLAINTEXT, "stdin reaches the child untouched");
    }

    #[cfg(windows)]
    #[test]
    fn run_cli_feeds_a_large_stdin_without_deadlocking() {
        // No Windows box tool is a byte-exact echo, so the claim here is the
        // one `secret-tool store` depends on: an 80 KiB stdin, past any pipe
        // buffer, is written to EOF before the child is waited on, and the
        // child exits successfully. The byte-exact claim is the `cat` test.
        let comspec = std::env::var("ComSpec").unwrap_or_else(|_| "cmd.exe".into());
        let large = br#"{"k":"v"},"#.repeat(8192);
        let outcome = run_cli(&comspec, &["/c", "more"], &large, |_| None);
        assert!(
            matches!(outcome, CliOutcome::Ok(_)),
            "the child read 80 KiB to EOF and exited 0, got {outcome:?}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn run_cli_reports_a_failing_child_with_its_stderr() {
        let outcome = run_cli(
            "sh",
            &["-c", "echo manyproxy-boom 1>&2; exit 3"],
            &[],
            |words| {
                words
                    .contains("manyproxy-boom")
                    .then_some(CliOutcome::EntryMissing)
            },
        );
        assert!(
            matches!(outcome, CliOutcome::EntryMissing),
            "the classifier reads the child's stderr, got {outcome:?}"
        );
        let outcome = run_cli(
            "sh",
            &["-c", "echo manyproxy-boom 1>&2; exit 3"],
            &[],
            |_| None,
        );
        let CliOutcome::Failed(reason) = outcome else {
            panic!("a failing child is Failed, got {outcome:?}");
        };
        assert!(
            reason.contains("manyproxy-boom"),
            "stderr is the cause: {reason}"
        );
    }

    #[cfg(windows)]
    #[test]
    fn run_cli_reports_a_failing_child_with_its_stderr() {
        let comspec = std::env::var("ComSpec").unwrap_or_else(|_| "cmd.exe".into());
        let args = ["/c", "echo manyproxy-boom 1>&2 & exit 3"];
        let outcome = run_cli(&comspec, &args, &[], |words| {
            words
                .contains("manyproxy-boom")
                .then_some(CliOutcome::EntryMissing)
        });
        assert!(
            matches!(outcome, CliOutcome::EntryMissing),
            "the classifier reads the child's stderr, got {outcome:?}"
        );
        let outcome = run_cli(&comspec, &args, &[], |_| None);
        let CliOutcome::Failed(reason) = outcome else {
            panic!("a failing child is Failed, got {outcome:?}");
        };
        assert!(
            reason.contains("manyproxy-boom"),
            "stderr is the cause: {reason}"
        );
    }
}

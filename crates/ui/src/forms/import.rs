//! Import: what was pasted, dropped or picked, and what the interface says
//! about it before a row exists.
//!
//! Belongs: the intake's shape (typed text, picked files, dropped paths), the
//! decision between importing at once, showing a preview, adding a
//! subscription and refusing, the file names the preview shows, and the words
//! for a refused link. Not here: the parsing (`manyproxy_core::import_text`,
//! `import_multi_file_contents`), the store write (the worker), or the
//! dialog's layout (`crate::sheet`).
//!
//! The rule is the product's: paste imports directly when the content parses
//! cleanly; files and drag-drop go through a preview; and the preview is shown
//! only for an ambiguous multi-source, never for one clean paste.

use std::path::{Path, PathBuf};

use manyproxy_core::{
    import_multi_file_contents, is_addsub_attempt, is_bare_http_url, is_library_export,
    BatchResult, ImportErrorKind, ImportFailure,
};

use crate::t;
use crate::tf;
use crate::tpf;

/// What the user handed over. Each source is kept apart until the commit, so
/// a `.conf` file keeps its stem and a typed link keeps its own index.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Intake {
    /// What was typed or pasted, verbatim.
    pub text: String,
    /// Files picked in the dialog or dropped on the window, by path.
    pub files: Vec<PathBuf>,
}

impl Intake {
    pub fn pasted(text: impl Into<String>) -> Intake {
        Intake {
            text: text.into(),
            files: Vec::new(),
        }
    }

    pub fn files(files: Vec<PathBuf>) -> Intake {
        Intake {
            text: String::new(),
            files,
        }
    }

    /// Whether the intake holds only pasted text: the one source that
    /// imports without a preview.
    pub fn is_paste(&self) -> bool {
        self.files.is_empty() && !self.text.trim().is_empty()
    }

    pub fn is_empty(&self) -> bool {
        self.text.trim().is_empty() && self.files.is_empty()
    }

    /// How many sources the intake holds: the typed text is one when it says
    /// anything, and every file is one.
    pub fn sources(&self) -> usize {
        usize::from(!self.text.trim().is_empty()) + self.files.len()
    }
}

/// The import preview: the intake waiting for the user's word, and what it
/// became when it was read. The commit reads the files again, so what lands
/// is what is on disk at the commit and not what was there at the preview.
pub struct Preview {
    pub intake: Intake,
    /// The files' names, without their folders.
    pub names: Vec<String>,
    /// The names of the configs the preview found, in the order the intake
    /// holds them: what the commit will add, so the user checks it first.
    pub found: Vec<String>,
    /// How many configs the preview found.
    pub configs: usize,
    /// The first link that did not parse, at the user's level.
    pub first_failure: Option<String>,
    /// How many links did not parse.
    pub failures: usize,
}

impl Preview {
    /// Reads the intake for the preview. The files are read once here to say
    /// what they hold; the commit reads them again.
    pub fn read(intake: Intake) -> Preview {
        let (batch, unreadable) = parse(&intake);
        let lines = source_lines(&intake.text);
        Preview {
            names: file_names(&intake.files),
            found: batch
                .configs
                .iter()
                .map(|config| config.name.clone())
                .collect(),
            configs: batch.configs.len(),
            failures: batch.failures.len() + unreadable.len(),
            first_failure: batch
                .failures
                .first()
                .map(|failure| refusal_reason(failure, &lines))
                .or_else(|| unreadable.first().cloned()),
            intake,
        }
    }

    /// The count line over the preview's fields: `3 configs in 2 files`.
    pub fn summary(&self) -> String {
        let from = match (self.intake.text.trim().is_empty(), self.names.len()) {
            (false, 0) => t!("import.from.paste").to_owned(),
            (true, 1) => tf!("import.from.file", file = self.names[0]),
            (true, n) => tpf!("import.from.files", n),
            (false, 1) => tf!("import.from.paste-file", file = self.names[0]),
            (false, n) => tpf!("import.from.paste-files", n),
        };
        format!("{} {from}", counted(self.configs, "config", "configs"))
    }
}

/// What the intake becomes.
#[derive(Clone, Debug, PartialEq)]
pub enum Verdict {
    /// One clean paste: import it now, no dialog.
    Direct,
    /// A single subscription address: a source to add, not configs.
    Subscription { url: String },
    /// A file, or more than one source: show the preview first.
    Preview,
    /// Nothing importable was handed over: say why, write nothing.
    Refused { words: String },
}

/// A file read for the intake: its name and its text.
type ReadFile = (String, String);

/// Reads every file the intake names. A file that cannot be read is named
/// beside the ones that parsed, never a reason to drop the rest.
pub fn read_files(files: &[PathBuf]) -> (Vec<ReadFile>, Vec<String>) {
    let mut read = Vec::new();
    let mut unreadable = Vec::new();
    for path in files {
        let name = basename(path);
        match manyproxy_core::read_import_file(path) {
            manyproxy_core::ImportFileRead::Text(content) => read.push((name, content)),
            manyproxy_core::ImportFileRead::Unreadable => unreadable.push(name),
            manyproxy_core::ImportFileRead::Refused(reason) => {
                unreadable.push(tf!("import.file-refused", name = name, reason = reason));
            }
        }
    }
    (read, unreadable)
}

/// The file's name without its folders, which is all the preview shows: a
/// path is the user's business, not the dialog's.
pub fn basename(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_string_lossy().into_owned())
}

/// The names the preview lists for the files it was given.
pub fn file_names(files: &[PathBuf]) -> Vec<String> {
    files.iter().map(|path| basename(path)).collect()
}

/// Parses the intake exactly as the commit will: typed text and files
/// together, so a typed link is neither dropped nor parsed twice.
pub fn parse(intake: &Intake) -> (BatchResult, Vec<String>) {
    let (mut files, unreadable) = read_files(&intake.files);
    if !intake.text.trim().is_empty() {
        files.insert(0, (String::new(), intake.text.clone()));
    }
    let refs: Vec<(&str, &str)> = files
        .iter()
        .map(|(name, content)| (name.as_str(), content.as_str()))
        .collect();
    (import_multi_file_contents(&refs), unreadable)
}

/// Decides what becomes of an intake. The preview is not parsed here: it is
/// read once by [`Preview::read`], and again by the worker at the commit.
pub fn decide(intake: &Intake) -> Verdict {
    if intake.is_empty() {
        return Verdict::Refused {
            words: "Nothing was imported: the paste was empty. Paste a share link, one per line."
                .to_owned(),
        };
    }
    let text = intake.text.trim();
    if intake.is_paste() {
        // A subscription address or an add-subscription link is a source to
        // add: the batch path reads an `https://` line as a broken proxy.
        if is_bare_http_url(text) {
            return Verdict::Subscription {
                url: text.to_owned(),
            };
        }
        if is_addsub_attempt(text) {
            return match manyproxy_core::parse_addsub_link(text) {
                Ok(request) => Verdict::Subscription { url: request.url },
                Err(error) => Verdict::Refused {
                    words: tf!(
                        "import.sub.refused",
                        reason = refusal_reason_for(error.kind)
                    ),
                },
            };
        }
        if is_library_export(text) {
            return Verdict::Refused {
                words: t!("import.backup").to_owned(),
            };
        }
        return match manyproxy_core::import_text(text) {
            batch if batch.failures.is_empty() => Verdict::Direct,
            batch if batch.configs.is_empty() => Verdict::Refused {
                words: refusal_words(&batch, &[], &source_lines(text)),
            },
            // Some parsed and some did not: the good ones are worth a look
            // before they land, so the paste is treated as a preview.
            _ => Verdict::Preview,
        };
    }
    let (batch, unreadable) = parse(intake);
    if batch.configs.is_empty() {
        let lines = source_lines(&intake.text);
        return Verdict::Refused {
            words: refusal_words(&batch, &unreadable, &lines),
        };
    }
    Verdict::Preview
}

/// The lines of `text` that say something, as core numbers them: a failure's
/// index counts the lines that were not blank, so this is the list it indexes.
pub fn source_lines(text: &str) -> Vec<&str> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect()
}

/// What the first-run plate and the import dialog say when nothing could be
/// imported: what did not happen, why, and the next step.
///
/// `lines` are the pasted lines that say something, in order, as
/// [`source_lines`] gives them. Core redacts a refused line's label
/// (`openvpn://…@host`) because it may hold a credential, so the link kind is
/// read from the source line its failure's index names, and from the redacted
/// label when the index is not a line of this text.
pub fn refusal_words(batch: &BatchResult, unreadable: &[String], lines: &[&str]) -> String {
    let mut words = String::from("Nothing was imported");
    match batch.failures.first() {
        Some(failure) => {
            words.push_str(": ");
            words.push_str(&refusal_reason(failure, lines));
            words.push('.');
        }
        None if !unreadable.is_empty() => {
            words.push_str(&tf!("import.unreadable", names = unreadable.join(", ")));
        }
        None => words.push_str(t!("import.nothing-links")),
    }
    if batch.failures.len() > 1 {
        words.push_str(&tf!("import.more-failed", more = batch.failures.len() - 1));
    }
    words
}

/// One refused link in the voice's middle sentence: the link kind as the
/// user wrote it, and why it was refused at the user's level.
pub fn refusal_reason(failure: &ImportFailure, lines: &[&str]) -> String {
    let reason = refusal_reason_for(failure.code);
    match link_kind(failure, lines) {
        Some(kind) => tf!(
            "import.refused.reason",
            scheme = kind.scheme,
            reason = reason
        ),
        None => tf!(
            "import.refused.line",
            index = failure.index + 1,
            reason = reason
        ),
    }
}

/// A refused line's scheme, with its separator so the sentence reads as the
/// kind: `openvpn://`.
struct LinkKind {
    scheme: String,
}

/// The link kind a refusal names. The source line is used only when it is
/// the line core redacted into the failure's label, so a failure is never
/// blamed on a line it did not come from. `None` for a line with no scheme.
fn link_kind(failure: &ImportFailure, lines: &[&str]) -> Option<LinkKind> {
    let label = failure.label.trim();
    let source = lines
        .get(failure.index)
        .map(|line| line.trim())
        .filter(|line| !line.is_empty() && label.starts_with(&redacted_head(line)));
    let scheme = source
        .unwrap_or(label)
        .split_once("://")?
        .0
        .trim()
        .to_ascii_lowercase();
    if scheme.is_empty() {
        return None;
    }
    Some(LinkKind {
        scheme: format!("{scheme}://"),
    })
}

/// A link up to and including its scheme separator: the part core's redaction
/// always keeps, so a label and its source line agree on it.
fn redacted_head(link: &str) -> String {
    match link.find("://") {
        Some(at) => link[..at + 3].to_ascii_lowercase(),
        None => link.to_owned(),
    }
}

/// Why a link was refused, by core's own kind. Keyed on the typed code and
/// not on core's sentence, so a wording change in core cannot degrade it.
fn refusal_reason_for(code: ImportErrorKind) -> String {
    match code {
        ImportErrorKind::UnknownScheme => t!("import.reason.unknown-scheme").to_owned(),
        ImportErrorKind::BadPort => t!("import.reason.bad-port").to_owned(),
        ImportErrorKind::BadHost => t!("import.reason.bad-host").to_owned(),
        ImportErrorKind::MissingCredential => t!("import.reason.missing-credential").to_owned(),
        ImportErrorKind::BadBase64 => t!("import.reason.bad-base64").to_owned(),
        ImportErrorKind::NonUtf8 => t!("import.reason.non-utf8").to_owned(),
        ImportErrorKind::InvalidJson => t!("import.reason.invalid-json").to_owned(),
        ImportErrorKind::SsPlugin => t!("import.reason.ss-plugin").to_owned(),
        ImportErrorKind::Empty => t!("import.reason.empty").to_owned(),
    }
}

/// A count with its noun: `1 config`, `3 configs`. The product pluralises
/// honestly and never says "1 configs" or "config(s)".
pub fn counted(count: usize, one: &str, many: &str) -> String {
    if count == 1 {
        format!("1 {one}")
    } else {
        format!("{count} {many}")
    }
}

/// The count line the plate and the toasts say: `3 configs imported`.
pub fn imported_words(count: usize) -> String {
    counted(count, "config imported", "configs imported")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn import_files_label_basenames() {
        assert_eq!(
            file_names(&[
                PathBuf::from("/tmp/a.conf"),
                PathBuf::from("b.json"),
                // A Windows drive path only splits on Windows: on Unix the
                // backslash is a legal filename character, and `file_name`
                // keeps the whole string. No real user hands the dialog a
                // foreign platform's path - the file dialog and drag-drop
                // both speak the running platform - so the assert pins the
                // platform's own reading.
                PathBuf::from(if cfg!(windows) {
                    "C:\\drops\\home.txt"
                } else {
                    "/drops/home.txt"
                }),
            ]),
            ["a.conf", "b.json", "home.txt"]
        );
        assert!(file_names(&[]).is_empty());
        // Core's own label, which the dialog's words reuse, drops folders
        // too: `file_basename` splits on both separators, so the Windows
        // literal reads the same on every platform.
        assert_eq!(
            manyproxy_core::import_files_label(Some("C:\\drops\\home.conf"), None),
            Some("File: home.conf".to_owned())
        );
        assert_eq!(
            manyproxy_core::import_files_label(
                None,
                Some(&[
                    ("/tmp/a.conf".to_owned(), "x".to_owned()),
                    ("b.json".to_owned(), "y".to_owned())
                ])
            ),
            Some("Files: a.conf, b.json".to_owned())
        );
    }

    /// Old `tests/library.rs`: every scheme the product refuses is named with
    /// its kind and a reason, and never with a developer's aside. `masque://`
    /// and `tailscale://` are served protocols now: a bare `x` is refused for
    /// its missing credential, not as a VPN kind, and a whole link imports.
    #[test]
    fn a_refused_link_names_its_kind_and_reason() {
        for link in [
            "openvpn://user:pw@vpn.example.com",
            "masque://x",
            "tailscale://x",
            "openconnect://x",
            "hysteria2+realm://x",
        ] {
            let Verdict::Refused { words } = decide(&Intake::pasted(link)) else {
                panic!("{link} is refused");
            };
            assert!(
                words.starts_with("Nothing was imported: `"),
                "{link}: {words}"
            );
            assert!(
                !words.contains("VPN protocol"),
                "{link}: no served protocol is called a VPN kind: {words}"
            );
            for aside in ["1.14.2", "sing-box", "custom-config"] {
                assert!(
                    !words.contains(aside),
                    "{link}: no developer aside: {words}"
                );
            }
        }
        assert_eq!(
            decide(&Intake::pasted(
                "tailscale://tskey-auth-x@controlplane.example.com#t"
            )),
            Verdict::Direct,
            "a tailscale link imports"
        );
        assert_eq!(
            decide(&Intake::pasted(
                "masque://k@198.51.100.9:443?ip=10.0.0.2/32&public-key=s#m"
            )),
            Verdict::Direct,
            "a masque link imports"
        );
        let Verdict::Refused { words } =
            decide(&Intake::pasted("openvpn://user:pw@vpn.example.com"))
        else {
            panic!("openvpn is refused");
        };
        assert_eq!(
            words,
            "Nothing was imported: `openvpn://` is not a link kind ManyProxy can import. Paste a vless, vmess, trojan, ss or hysteria2 link, one per line."
        );
        let Verdict::Refused { words } = decide(&Intake::pasted("trojan://pw@host:70000")) else {
            panic!("a bad port is refused");
        };
        assert_eq!(
            words,
            "Nothing was imported: `trojan://` has a port that is not a number from 1 to 65535."
        );
    }

    #[test]
    fn a_clean_paste_is_direct_and_a_file_is_a_preview() {
        let link = "vless://11111111-2222-4333-8444-555555555555@a.example.com:443#one";
        assert!(matches!(decide(&Intake::pasted(link)), Verdict::Direct));
        assert!(matches!(
            decide(&Intake::pasted("bogus://x")),
            Verdict::Refused { .. }
        ));
        let missing = Intake::files(vec![PathBuf::from("C:/no/such/file.txt")]);
        assert!(matches!(decide(&missing), Verdict::Refused { .. }));
        let both = Intake {
            text: link.to_owned(),
            files: vec![PathBuf::from("C:/no/such/file.txt")],
        };
        assert!(matches!(decide(&both), Verdict::Preview));
    }

    #[test]
    fn a_subscription_address_is_a_source_not_a_broken_proxy() {
        assert_eq!(
            decide(&Intake::pasted("https://example.com/sub.txt")),
            Verdict::Subscription {
                url: "https://example.com/sub.txt".to_owned()
            }
        );
    }

    #[test]
    fn a_library_backup_is_refused_with_its_own_reason() {
        let Verdict::Refused { words } =
            decide(&Intake::pasted(r#"{"library":[],"subscriptions":[]}"#))
        else {
            panic!("a backup is refused");
        };
        assert!(words.contains("library backup"), "{words}");
        assert!(words.contains("Restore it from Settings"), "{words}");
    }

    #[test]
    fn twenty_links_parse_to_twenty_configs() {
        let text: String = (1..=20)
            .map(|n| {
                format!(
                    "vless://11111111-2222-4333-8444-5555555555{n:02x}@n{n}.example.com:443#n{n}\n"
                )
            })
            .collect();
        let batch = manyproxy_core::import_text(&text);
        assert_eq!(batch.configs.len(), 20);
        assert!(batch.failures.is_empty());
        assert!(matches!(decide(&Intake::pasted(text)), Verdict::Direct));
    }

    /// Core's failure index counts the lines that say something, so a blank
    /// line before a refused link never blames the wrong line.
    #[test]
    fn a_blank_line_does_not_shift_the_refused_line() {
        let text = "\nvless://11111111-2222-4333-8444-555555555555@a.example.com:443#one\n\nopenvpn://user:pw@vpn.example.com\n";
        let batch = manyproxy_core::import_text(text);
        let lines = source_lines(text);
        let failure = batch.failures.first().expect("openvpn is refused");
        assert_eq!(lines[failure.index], "openvpn://user:pw@vpn.example.com");
        assert!(
            refusal_reason(failure, &lines).contains("`openvpn://`"),
            "{}",
            refusal_reason(failure, &lines)
        );
    }

    #[test]
    fn the_preview_summary_names_its_sources() {
        let preview = Preview::read(Intake::files(vec![
            PathBuf::from("C:/no/such/a.txt"),
            PathBuf::from("C:/no/such/b.txt"),
        ]));
        assert_eq!(preview.names, ["a.txt", "b.txt"]);
        assert_eq!(preview.summary(), "0 configs in 2 files");
        assert_eq!(preview.failures, 2, "each unreadable file is a failure");
    }
}

# ManyProxy: Release Packaging

The portable Windows release layout, and the checklist that produces it. The
release workflow (`.github/workflows/release.yml`) performs these steps; this
page explains what it builds and why. Every binary name and path below is
named after the constant or function in the code that decides it, so the
reference survives edits.

`PACKAGING-NOTES.md` holds the reasons behind these rules.

## 1. Version and binary name

- Package name and version come from `Cargo.toml`: `name = "manyproxy"` and
  the `[package] version`. There is no `[[bin]]` rename, so the release exe is
  `manyproxy.exe` on Windows.
- The in-app version is the same number: `APP_VERSION` in
  `crates/core/src/consts.rs` is `env!("CARGO_PKG_VERSION")`, and the About
  dialog prints it next to the build hash.
- The release gate refuses a tag that does not match the `Cargo.toml`
  version, so the tag, the ZIP name and the About dialog always agree.

## 2. The release ZIP

```
manyproxy-v<version>-windows-amd64.zip
  manyproxy-v<version>-windows-amd64\
    manyproxy.exe         <- target\release\manyproxy.exe
    sing-box.exe          <- stock engine (pinned, verified by digest)
    sing-box-awg.exe      <- the AmneziaWG fork (pinned, verified by digest)
    xray.exe              <- Xray-core (pinned, verified by digest)
    README.md
    THIRD-PARTY-NOTICES.md
    licenses\GPL-3.0.txt
    licenses\MPL-2.0.txt
```

The workflow asserts this layout: any other top-level file fails the job, and
so does any other file in `licenses\`. It is a ZIP and only a ZIP: there is no
installer.

Each release also publishes, beside the ZIP:

- `SHA256SUMS.txt`, covering every published file;
- an SPDX SBOM of the Rust dependency graph;
- a Sigstore provenance attestation over the ZIP and the staged binaries;
- a Sigstore attestation of the SBOM.

A `windows-arm64` row builds the same layout for arm64. It is gated: the zip
is published only when the full gate passes and every pinned engine has a
verifiable arm64 asset, otherwise the release says the asset was withheld.

## 3. Where the engines must sit

Engines are resolved from the app directory only, never from `PATH`, and are
never downloaded by the app. "App directory" is the folder holding the
running exe (`current_app_dir` in `crates/core/src/engine.rs`).

| Engine | Constant | Windows file | Needed by |
| --- | --- | --- | --- |
| stock | `ENGINE_BINARY_BASE` | `sing-box.exe` | most rows |
| fork | `FORK_BINARY_BASE` | `sing-box-awg.exe` | AmneziaWG, Noise and XHTTP rows |
| xray | `XRAY_BINARY_BASE` | `xray.exe` | rows that need Xray's own features |
| extra core | none (the user's) | the name in the row | that one row |

An **extra core** is an executable the user supplies. Its name must be a plain
file name in the app directory: `resolve_extra_binary_in` refuses an empty
name, a path, or an absolute path before it looks at the filesystem. A file
that is not there is reported as missing, naming the app directory. Several
extra-core configs can serve at once, one process each.

## 4. Data paths

All runtime data lives in a `data\` folder beside the exe:
`DATA_DIR_NAME` in `crates/core/src/store.rs`, resolved through
`app_data_dir_in`. The old `%APPDATA%\ManyProxy` and `$HOME/.manyproxy`
defaults are banned and never read.

| File | Written by | Overridden by |
| --- | --- | --- |
| `data\library.db` | `Store::default_path` | `MANYPROXY_DB` |
| `data\manyproxy-export.json` | `Store::default_export_path` | `MANYPROXY_EXPORT` |
| `data\manyproxy-logs.txt` | `Store::default_logs_path` | `MANYPROXY_LOGS` |
| `data\rule-sets\` | `rule_sets_dir` | `MANYPROXY_RULE_SETS_DIR` |
| `data\library.db.bak-*` | the pre-restore backup | |
| `data\library.db.corrupt-*` | `quarantine_corrupt_file` | |

An export is written only after an explicit confirm, and cancel writes
nothing.

Because the data lives inside the portable folder, uninstalling is deleting
the folder. The only state outside it is the opt-in `HKCU\...\Run` autostart
entry. There are no services, drivers, or system proxy, DNS or route writes.

## 5. Release checklist

The workflow runs these steps. To build a release by hand, follow the same
order.

1. Confirm the tag matches `cargo metadata --no-deps`.
2. Run the gate: `cargo fmt --check`,
   `cargo clippy --locked --all-targets -- -D warnings` and the test suite,
   then `cargo build --release --locked`.
3. Fetch each pinned engine. Verify its digest against the committed
   `pins/sidecars.sha256` before any extraction or execution, and against the
   upstream's own manifest as corroboration.
4. Extract, and run `version` on the fork and on xray. The output is printed
   as evidence; identity has already been proved by the digest.
5. Stage the layout from section 2 and assert it.
6. Generate the SBOM, attest provenance over the ZIP and binaries, and attest
   the SBOM.
7. Publish the ZIP, `SHA256SUMS.txt`, the SBOM and both attestation bundles,
   then verify the published attestations.
8. Record the version and the git hash in the release notes. The workflow
   writes them into the release body. The first release built from this
   checklist should also record the build's wall time and the rustc version.
9. Smoke test the published ZIP on a clean machine or VM. Run it as shipped
   first and start one row per engine; then delete the three engines and
   confirm each start fails with a message naming the rows, the expected
   file and the folder searched, never a silent fallback or a download.

The app does not migrate a store from anywhere else: a library outside the
`data\` folder is never read or copied.

## 6. Rules that do not change

No auto-update that replaces binaries, no telemetry, no admin by default, no
TUN or privileged helper. The app is the only thing that reads the data
folder, and it reads nothing outside its own folder.

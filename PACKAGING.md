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
    mihomo.exe            <- the engine (pinned, verified by digest)
    README.md
    THIRD-PARTY-NOTICES.md
    licenses\GPL-3.0.txt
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
is published only when the full gate passes and the pinned engine verifies
against its committed digest. If that row fails, the amd64 release still ships
and the release body says the arm64 row was red.

## 3. Where the engine must sit

The engine is resolved from the app directory only, never from `PATH`, and is
never downloaded by the app. "App directory" is the folder holding the
running exe (`current_app_dir` in `crates/core/src/engine.rs`).

| Engine | Constant | Windows file | Needed by |
| --- | --- | --- | --- |
| mihomo | `ENGINE_BINARY_BASE` | `mihomo.exe` | every row |
| extra core | none (the user's) | the name in the row | that one row |

`ENGINE_BINARY_BASE` has kept its name from when it named a different engine.
`resolve_fork_binary` and `resolve_xray_binary` beside it now always refuse:
they exist so an upgraded install still closes the engines the previous
version left running.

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
3. Fetch the pinned engine. Verify its digest against the committed
   `pins/sidecars.sha256` before any extraction or execution. mihomo's
   release publishes no checksum asset, so the committed pin is the only
   authenticity check and there is no upstream manifest to corroborate it.
4. Extract, and run `-v` on the engine. It must report the pinned version.
5. Stage the layout from section 2 and assert it.
6. Generate the SBOM, attest provenance over the ZIP and binaries, and attest
   the SBOM.
7. Publish the ZIP, `SHA256SUMS.txt`, the SBOM and both attestation bundles,
   then verify the published attestations.
8. Record the version and the git hash in the release notes. The workflow
   writes them into the release body. The first release built from this
   checklist should also record the build's wall time and the rustc version.
9. Smoke test the published ZIP on a clean machine or VM. Run it as shipped
   first and start a row; then delete `mihomo.exe` and
   confirm the start fails with a message naming the rows, the expected
   file and the folder searched, never a silent fallback or a download.

A `workflow_dispatch` of the workflow rehearses every step above and stops
before publishing: it creates no release. Use it to prove a change to this
file before tagging.

The app does not migrate a store from anywhere else: a library outside the
`data\` folder is never read or copied.

## 6. Rules that do not change

No auto-update that replaces binaries, no telemetry, no admin by default, no
TUN or privileged helper. The app is the only thing that reads the data
folder, and it reads nothing outside its own folder.

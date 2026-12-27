# ManyProxy: Release Packaging

The portable release layouts for every target, and the checklist that produces
them. The release workflow (`.github/workflows/release.yml`) performs these
steps; this page explains what it builds and why. Every binary name and path
below is named after the constant or function in the code that decides it, so
the reference survives edits.

## 1. Version and binary name

- Package name and version come from `Cargo.toml`: `name = "manyproxy"` and
  the `[package] version`. There is no `[[bin]]` rename, so the release
  executable is `manyproxy.exe` on Windows and `manyproxy` elsewhere
  (`engine_binary_file_name` and `sidecar_binary_names` in
  `crates/core/src/engine.rs` apply the same `.exe` rule to the engine).
- The in-app version is the same number: `APP_VERSION` in
  `crates/core/src/consts.rs` is `env!("CARGO_PKG_VERSION")`, and the
  Settings footer prints it.
- Every release job refuses a tag that does not match the `Cargo.toml`
  version, so the tag, the archive name and the in-app version always agree.

## 2. Targets and archives

Five targets, one layout. Windows is a ZIP; Linux and macOS are `.tar.gz`.

| Target | Runner | Archive | Sums file |
| --- | --- | --- | --- |
| `windows-amd64` | `windows-latest` | `.zip` | `SHA256SUMS.txt` |
| `windows-arm64` | `windows-11-arm` | `.zip` | `SHA256SUMS-windows-arm64.txt` |
| `linux-amd64` | `ubuntu-24.04` | `.tar.gz` | `SHA256SUMS-linux-amd64.txt` |
| `linux-arm64` | `ubuntu-24.04-arm` | `.tar.gz` | `SHA256SUMS-linux-arm64.txt` |
| `macos-arm64` | `macos-15` | `.tar.gz` | `SHA256SUMS-macos-arm64.txt` |
| `macos-amd64` | `macos-15-intel` | `.tar.gz` | `SHA256SUMS-macos-amd64.txt` |

```
manyproxy-v<version>-<target>.zip | .tar.gz
  manyproxy-v<version>-<target>\
    manyproxy[.exe]       <- target\release\manyproxy[.exe]
    mihomo[.exe]          <- the engine (pinned, verified by digest)
    README.md
    THIRD-PARTY-NOTICES.md
    licenses\GPL-3.0.txt
    licenses\Inter-LICENSE.txt
    licenses\IBMPlexMono-LICENSE.txt
    licenses\rune-svg-LICENSE-BSD-3-CLAUSE.txt
```

The workflow asserts this layout twice on the unix rows: once on the staged
tree and once on the archive **unpacked somewhere else**, so a tar that
dropped, renamed or added an entry cannot ship. It also asserts that both
binaries are executable after that unpack. There is no installer.

Why a tarball off Windows: a ZIP made portably has no reliable home for the
Unix executable bit, and neither does an Actions artifact (upload-artifact
flattens every file to `644`). A tarball keeps the bit, and the archive is
built in the job that built the binaries, never from a downloaded artifact.
It is made with GNU tar on every row (`gtar` on macOS, where plain `tar` is
BSD): sorted entries, numeric owner `0/0`, a fixed mtime, so the same commit
and engine give the same bytes.

Each target's runner is also where its gate runs: `cargo fmt --check`, `cargo
clippy -- -D warnings`, `cargo nextest run --profile ci` and the doctests, on
that OS and CPU, before the release build. Each runner image is pinned, not
`-latest`: the glibc the Linux binaries link and the SDK the macOS binary
links are part of what a user downloads, and they should move only when this
page's table does.

The `windows-amd64` row is primary. It creates the GitHub release. The other
five are gated rows in the `unix` and `windows-arm64` jobs: each stands alone
(`fail-fast: false`), publishes through its own leg of `publish-extra` only
when its build job left an artifact, and a red row ships nothing for its
target. `release-body` then states each extra row's result from the release's
own asset list: green only when both the archive and its sums file are on the
release. A red row never touches another row.

Each target also publishes, beside its archive:

- its `SHA256SUMS-<target>.txt`, covering every published file of that target
  (the primary row keeps the historical name `SHA256SUMS.txt`);
- an SPDX SBOM of the Rust dependency graph;
- a Sigstore provenance attestation over the archive and the staged binaries;
- a Sigstore attestation of the SBOM.

The sums file keeps the historical `SHA256SUMS.txt` name on `windows-amd64`
only. Every other target uses `SHA256SUMS-<target>.txt`: the binaries inside
every archive share the generic names `manyproxy` and `mihomo`, so one merged
file would list each name five times.

## 3. Where the engine must sit

The engine is resolved from the app directory only, never from `PATH`, and is
never downloaded by the app. "App directory" is the folder holding the
running exe (`current_app_dir` in `crates/core/src/engine.rs`).

| Engine | Constant | Windows file | Linux and macOS file | Needed by |
| --- | --- | --- | --- | --- |
| mihomo | `ENGINE_BINARY_BASE` | `mihomo.exe` | `mihomo` | every row |

Six engine assets are pinned in `pins/sidecars.sha256`, one per target plus
`darwin-amd64`: the Windows ones are `.zip` archives holding one executable,
and the Linux and macOS ones are a **bare gzipped executable** each (not
archives): `gzip -dc` it, `chmod +x`, then probe it with `-v`.

`ENGINE_BINARY_BASE` has kept its name from when it named a different engine.
`resolve_fork_binary` and `resolve_xray_binary` beside it now always refuse:
they exist so an upgraded install still closes the engines the previous
version left running.

## 4. Data paths

All runtime data lives in a `data` folder beside the executable (`data\` on
Windows):
`DATA_DIR_NAME` in `crates/core/src/store.rs`, resolved through
`app_data_dir_in`. The old `%APPDATA%\ManyProxy` and `$HOME/.manyproxy`
defaults are banned and never read.

| File | Written by | Overridden by |
| --- | --- | --- |
| `data\library.db` | `Store::default_path` | `MANYPROXY_DB` |
| `data\manyproxy-export.json` | `Store::default_export_path` | `MANYPROXY_EXPORT` |
| `data\manyproxy-logs.txt` | `Store::default_logs_path` | `MANYPROXY_LOGS` |
| `data\rule-sets\` | `rule_sets_dir` | `MANYPROXY_RULE_SETS_DIR` |
| `data\library.db.bak-*` | pre-upgrade / pre-restore backups | |
| `data\library.db.corrupt-*` | `quarantine_corrupt_file` | |

This build's UI writes no export file; the store's export path stays as an
internal seam.

Secrets at rest are sealed by the OS keystore of the signed-in user, so a
library does not travel between systems or accounts by design: Windows DPAPI
(`dpapi1:`), the macOS Keychain (`keychain1:`), the Linux Secret Service
(`secrets1:`). A row sealed under another marker names the one system that can
open it instead of being guessed at (`keystore.rs`, `marker_home`).

Because the data lives inside the portable folder, uninstalling is deleting
the folder. This build writes no registry state and no per-user config
outside the folder. There are no services,
drivers, or system proxy, DNS or route writes.

## 5. Release checklist

The workflow runs these steps. To build a release by hand, follow the same
order.

1. Confirm the tag matches `cargo metadata --no-deps`.
2. Run the gate: `cargo fmt --check`,
   `cargo clippy --locked --all-targets -- -D warnings` and the test suite,
   then `cargo build --release --locked`.
3. Fetch the pinned engine for that target. Verify its digest against the
   committed `pins/sidecars.sha256` before any extraction or execution. That
   pin is the only check the workflow enforces. To corroborate a pin when you
   add or bump one, GitHub records a `digest` on every release asset:
   `gh api repos/MetaCubeX/mihomo/releases/tags/v<version> --jq '.assets[]
   | "\(.digest)  \(.name)"'` must list the same SHA-256.
4. Extract, and run `-v` on the engine. It must report the pinned version.
5. Stage the layout from section 2 and assert it: on the staged tree, and on
   the archive unpacked elsewhere with both binaries still executable.
6. Generate the SBOM, attest provenance over the archive and binaries, and
   attest the SBOM.
7. Publish the archive, its sums file, the SBOM and both attestation bundles,
   then verify the published attestations.
8. Record the version and the git hash in the release notes. The workflow
   writes them into the release body. The first release built from this
   checklist should also record the build's wall time and the rustc version.
9. Smoke test the published archive on a clean machine or VM of that target.
   Run it as shipped first and start a row; then delete the engine
   (`mihomo.exe`, or `mihomo`) and confirm the start fails with a message
   naming the rows, the expected file and the folder searched, never a silent
   fallback or a download.

A `workflow_dispatch` of the workflow rehearses every step above, including
each row's attestation and sums, and stops before creating or editing a
release. Use it to prove a change to this file before tagging.

The app does not migrate a store from anywhere else: a library outside the
`data\` folder is never read or copied.

## 6. Rules that do not change

No auto-update that replaces binaries, no telemetry, no admin by default, no
TUN or privileged helper. The app is the only thing that reads the data
folder, and it reads nothing outside its own folder.

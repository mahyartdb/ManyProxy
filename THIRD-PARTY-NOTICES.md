# THIRD-PARTY-NOTICES for the ManyProxy release bundles

This file lists the third-party code that ships inside the
`manyproxy-v<tag>-<target>.zip` and `manyproxy-v<tag>-<target>.tar.gz`
releases: the Rust application and its
Cargo.lock-pinned crate dependencies, plus the one bundled engine
(`mihomo.exe` on Windows, `mihomo` elsewhere). It names each component plainly, links each component's
canonical upstream URL, and — for the bundled engine — ships the full license
text beside this file under `licenses/`, together with the licences of the
fonts and SVG code Rune embeds in the app binary. Other crates inside
`manyproxy.exe` are attributed by name and license string with links only; no
other crate license text is reproduced. Nothing in this file is marketing; it
is an attribution and license list, nothing more.

Subsection 2 was generated in-repo (committed, not built at bundle time) from
`Cargo.lock` via `cargo metadata --locked --format-version 1`.

## 1. The application itself

- `manyproxy` (built from this repository) — no separate license is claimed;
  the crate manifest declares none because the app is not published, and this
  repository carries no `LICENSE` file of its own. The license texts under
  `licenses/` cover the bundled engine listed in section 3 and the fonts and
  SVG code embedded through Rune; they make no statement about the manyproxy
  application itself.
- Rust toolchain (rustc/std, built the binaries) — MIT OR Apache-2.0
  (`https://github.com/rust-lang/rust/blob/master/LICENSE-MIT`,
  `https://github.com/rust-lang/rust/blob/master/LICENSE-APACHE`).

## 2. Pinned crate dependencies (Cargo.lock, short-form)
### MIT OR Apache-2.0 (87)
- [`base64@0.23.1`](https://crates.io/crates/base64/0.23.1)
- [`bitflags@2.13.2`](https://crates.io/crates/bitflags/2.13.2)
- [`bumpalo@3.20.3`](https://crates.io/crates/bumpalo/3.20.3)
- [`cc@1.4.7`](https://crates.io/crates/cc/1.4.7)
- [`cfg-if@1.0.5`](https://crates.io/crates/cfg-if/1.0.5)
- [`cmake@0.1.58`](https://crates.io/crates/cmake/0.1.58)
- [`crc32fast@1.5.6`](https://crates.io/crates/crc32fast/1.5.6)
- [`find-msvc-tools@0.1.13`](https://crates.io/crates/find-msvc-tools/0.1.13)
- [`flate2@1.1.11`](https://crates.io/crates/flate2/1.1.11)
- [`futures@0.3.34`](https://crates.io/crates/futures/0.3.34)
- [`futures-channel@0.3.34`](https://crates.io/crates/futures-channel/0.3.34)
- [`futures-core@0.3.34`](https://crates.io/crates/futures-core/0.3.34)
- [`futures-executor@0.3.34`](https://crates.io/crates/futures-executor/0.3.34)
- [`futures-io@0.3.34`](https://crates.io/crates/futures-io/0.3.34)
- [`futures-macro@0.3.34`](https://crates.io/crates/futures-macro/0.3.34)
- [`futures-sink@0.3.34`](https://crates.io/crates/futures-sink/0.3.34)
- [`futures-task@0.3.34`](https://crates.io/crates/futures-task/0.3.34)
- [`futures-util@0.3.34`](https://crates.io/crates/futures-util/0.3.34)
- [`getrandom@0.2.17`](https://crates.io/crates/getrandom/0.2.17)
- [`getrandom@0.4.3`](https://crates.io/crates/getrandom/0.4.3)
- [`hashbrown@0.17.1`](https://crates.io/crates/hashbrown/0.17.1)
- [`hashlink@0.12.2`](https://crates.io/crates/hashlink/0.12.2)
- [`http@1.6.0`](https://crates.io/crates/http/1.6.0)
- [`httparse@1.10.1`](https://crates.io/crates/httparse/1.10.1)
- [`itoa@1.0.18`](https://crates.io/crates/itoa/1.0.18)
- [`jobserver@0.1.35`](https://crates.io/crates/jobserver/0.1.35)
- [`js-sys@0.3.105`](https://crates.io/crates/js-sys/0.3.105)
- [`libc@0.2.192`](https://crates.io/crates/libc/0.2.192)
- [`log@0.4.35`](https://crates.io/crates/log/0.4.35)
- [`once_cell@1.21.4`](https://crates.io/crates/once_cell/1.21.4)
- [`percent-encoding@2.3.2`](https://crates.io/crates/percent-encoding/2.3.2)
- [`pkg-config@0.3.34`](https://crates.io/crates/pkg-config/0.3.34)
- [`proc-macro2@1.0.107`](https://crates.io/crates/proc-macro2/1.0.107)
- [`quote@1.0.47`](https://crates.io/crates/quote/1.0.47)
- [`regex@1.13.2`](https://crates.io/crates/regex/1.13.2)
- [`regex-automata@0.4.19`](https://crates.io/crates/regex-automata/0.4.19)
- [`regex-syntax@0.8.12`](https://crates.io/crates/regex-syntax/0.8.12)
- [`rustc_version@0.4.1`](https://crates.io/crates/rustc_version/0.4.1)
- [`rustls-pki-types@1.16.0`](https://crates.io/crates/rustls-pki-types/1.16.0)
- [`rustversion@1.0.23`](https://crates.io/crates/rustversion/1.0.23)
- [`semver@1.0.28`](https://crates.io/crates/semver/1.0.28)
- [`serde@1.0.230`](https://crates.io/crates/serde/1.0.230)
- [`serde_core@1.0.230`](https://crates.io/crates/serde_core/1.0.230)
- [`serde_derive@1.0.230`](https://crates.io/crates/serde_derive/1.0.230)
- [`serde_json@1.0.157`](https://crates.io/crates/serde_json/1.0.157)
- [`serde_spanned@1.1.1`](https://crates.io/crates/serde_spanned/1.1.1)
- [`shlex@2.0.1`](https://crates.io/crates/shlex/2.0.1)
- [`smallvec@1.16.6`](https://crates.io/crates/smallvec/1.16.6)
- [`syn@2.0.119`](https://crates.io/crates/syn/2.0.119)
- [`syn@3.0.6`](https://crates.io/crates/syn/3.0.6)
- [`thiserror@2.0.21`](https://crates.io/crates/thiserror/2.0.21)
- [`thiserror-impl@2.0.21`](https://crates.io/crates/thiserror-impl/2.0.21)
- [`toml@1.1.6+spec-1.1.0`](https://crates.io/crates/toml/1.1.6+spec-1.1.0)
- [`toml_datetime@1.1.1+spec-1.1.0`](https://crates.io/crates/toml_datetime/1.1.1+spec-1.1.0)
- [`toml_parser@1.1.3+spec-1.1.0`](https://crates.io/crates/toml_parser/1.1.3+spec-1.1.0)
- [`toml_writer@1.1.2+spec-1.1.0`](https://crates.io/crates/toml_writer/1.1.2+spec-1.1.0)
- [`ureq@3.6.0`](https://crates.io/crates/ureq/3.6.0)
- [`ureq-proto@0.7.2`](https://crates.io/crates/ureq-proto/0.7.2)
- [`utf8-zero@0.8.1`](https://crates.io/crates/utf8-zero/0.8.1)
- [`wasm-bindgen@0.2.128`](https://crates.io/crates/wasm-bindgen/0.2.128)
- [`wasm-bindgen-macro@0.2.128`](https://crates.io/crates/wasm-bindgen-macro/0.2.128)
- [`wasm-bindgen-macro-support@0.2.128`](https://crates.io/crates/wasm-bindgen-macro-support/0.2.128)
- [`wasm-bindgen-shared@0.2.128`](https://crates.io/crates/wasm-bindgen-shared/0.2.128)
- [`web-sys@0.3.105`](https://crates.io/crates/web-sys/0.3.105)
- [`widestring@1.2.1`](https://crates.io/crates/widestring/1.2.1)
- [`windows@0.62.2`](https://crates.io/crates/windows/0.62.2)
- [`windows_aarch64_gnullvm@0.52.6`](https://crates.io/crates/windows_aarch64_gnullvm/0.52.6)
- [`windows_aarch64_msvc@0.52.6`](https://crates.io/crates/windows_aarch64_msvc/0.52.6)
- [`windows_i686_gnu@0.52.6`](https://crates.io/crates/windows_i686_gnu/0.52.6)
- [`windows_i686_gnullvm@0.52.6`](https://crates.io/crates/windows_i686_gnullvm/0.52.6)
- [`windows_i686_msvc@0.52.6`](https://crates.io/crates/windows_i686_msvc/0.52.6)
- [`windows_x86_64_gnu@0.52.6`](https://crates.io/crates/windows_x86_64_gnu/0.52.6)
- [`windows_x86_64_gnullvm@0.52.6`](https://crates.io/crates/windows_x86_64_gnullvm/0.52.6)
- [`windows_x86_64_msvc@0.52.6`](https://crates.io/crates/windows_x86_64_msvc/0.52.6)
- [`windows-collections@0.3.2`](https://crates.io/crates/windows-collections/0.3.2)
- [`windows-core@0.62.2`](https://crates.io/crates/windows-core/0.62.2)
- [`windows-future@0.3.2`](https://crates.io/crates/windows-future/0.3.2)
- [`windows-implement@0.60.2`](https://crates.io/crates/windows-implement/0.60.2)
- [`windows-interface@0.59.3`](https://crates.io/crates/windows-interface/0.59.3)
- [`windows-link@0.2.1`](https://crates.io/crates/windows-link/0.2.1)
- [`windows-numerics@0.3.1`](https://crates.io/crates/windows-numerics/0.3.1)
- [`windows-result@0.4.1`](https://crates.io/crates/windows-result/0.4.1)
- [`windows-strings@0.5.1`](https://crates.io/crates/windows-strings/0.5.1)
- [`windows-sys@0.52.0`](https://crates.io/crates/windows-sys/0.52.0)
- [`windows-sys@0.61.2`](https://crates.io/crates/windows-sys/0.61.2)
- [`windows-targets@0.52.6`](https://crates.io/crates/windows-targets/0.52.6)
- [`windows-threading@0.2.1`](https://crates.io/crates/windows-threading/0.2.1)
### MIT (70)
- [`bytes@1.12.2`](https://crates.io/crates/bytes/1.12.2)
- [`embed-resource@3.0.12`](https://crates.io/crates/embed-resource/3.0.12)
- [`libsqlite3-sys@0.40.0`](https://crates.io/crates/libsqlite3-sys/0.40.0)
- [`procwatch@0.1.0`](https://crates.io/crates/procwatch/0.1.0)
- [`rsqlite-vfs@0.2.0`](https://crates.io/crates/rsqlite-vfs/0.2.0)
- [`rune@0.0.1`](https://crates.io/crates/rune/0.0.1)
- [`rune-a11y@0.0.1`](https://crates.io/crates/rune-a11y/0.0.1)
- [`rune-alloc@0.1.0`](https://crates.io/crates/rune-alloc/0.1.0)
- [`rune-codecs@0.1.0`](https://crates.io/crates/rune-codecs/0.1.0)
- [`rune-core@0.0.1`](https://crates.io/crates/rune-core/0.0.1)
- [`rune-cpu-boot@0.0.1`](https://crates.io/crates/rune-cpu-boot/0.0.1)
- [`rune-dbus@0.0.1`](https://crates.io/crates/rune-dbus/0.0.1)
- [`rune-deflate@0.1.0`](https://crates.io/crates/rune-deflate/0.1.0)
- [`rune-devtools@0.0.1`](https://crates.io/crates/rune-devtools/0.0.1)
- [`rune-edit@0.0.1`](https://crates.io/crates/rune-edit/0.0.1)
- [`rune-el@0.0.1`](https://crates.io/crates/rune-el/0.0.1)
- [`rune-font@0.1.0`](https://crates.io/crates/rune-font/0.1.0)
- [`rune-gpu@0.0.1`](https://crates.io/crates/rune-gpu/0.0.1)
- [`rune-headless@0.0.1`](https://crates.io/crates/rune-headless/0.0.1)
- [`rune-host@0.0.1`](https://crates.io/crates/rune-host/0.0.1)
- [`rune-i18n@0.1.0`](https://crates.io/crates/rune-i18n/0.1.0)
- [`rune-image@0.0.1`](https://crates.io/crates/rune-image/0.0.1)
- [`rune-jpeg@0.1.0`](https://crates.io/crates/rune-jpeg/0.1.0)
- [`rune-json@0.1.0`](https://crates.io/crates/rune-json/0.1.0)
- [`rune-justify@0.1.0`](https://crates.io/crates/rune-justify/0.1.0)
- [`rune-kit@0.0.1`](https://crates.io/crates/rune-kit/0.0.1)
- [`rune-kit-core@0.0.1`](https://crates.io/crates/rune-kit-core/0.0.1)
- [`rune-layout@0.0.1`](https://crates.io/crates/rune-layout/0.0.1)
- [`rune-media-av@0.0.1`](https://crates.io/crates/rune-media-av/0.0.1)
- [`rune-media-surface@0.0.1`](https://crates.io/crates/rune-media-surface/0.0.1)
- [`rune-motion@0.1.0`](https://crates.io/crates/rune-motion/0.1.0)
- [`rune-objc@0.1.0`](https://crates.io/crates/rune-objc/0.1.0)
- [`rune-paint@0.0.1`](https://crates.io/crates/rune-paint/0.0.1)
- [`rune-present@0.0.1`](https://crates.io/crates/rune-present/0.0.1)
- [`rune-preview@0.0.1`](https://crates.io/crates/rune-preview/0.0.1)
- [`rune-render-core@0.0.1`](https://crates.io/crates/rune-render-core/0.0.1)
- [`rune-render-fx@0.0.1`](https://crates.io/crates/rune-render-fx/0.0.1)
- [`rune-runtime@0.0.1`](https://crates.io/crates/rune-runtime/0.0.1)
- [`rune-runtime-a11y@0.0.1`](https://crates.io/crates/rune-runtime-a11y/0.0.1)
- [`rune-runtime-paint@0.0.1`](https://crates.io/crates/rune-runtime-paint/0.0.1)
- [`rune-shape@0.0.1`](https://crates.io/crates/rune-shape/0.0.1)
- [`rune-shell@0.0.1`](https://crates.io/crates/rune-shell/0.0.1)
- [`rune-staging@0.0.1`](https://crates.io/crates/rune-staging/0.0.1)
- [`rune-text@0.0.1`](https://crates.io/crates/rune-text/0.0.1)
- [`rune-text-raster@0.0.1`](https://crates.io/crates/rune-text-raster/0.0.1)
- [`rune-text-types@0.0.1`](https://crates.io/crates/rune-text-types/0.0.1)
- [`rune-time@0.1.0`](https://crates.io/crates/rune-time/0.1.0)
- [`rune-transfer@0.0.1`](https://crates.io/crates/rune-transfer/0.0.1)
- [`rune-unicode@0.1.0`](https://crates.io/crates/rune-unicode/0.1.0)
- [`rune-unix@0.1.0`](https://crates.io/crates/rune-unix/0.1.0)
- [`rune-vector@0.0.1`](https://crates.io/crates/rune-vector/0.0.1)
- [`rune-vk-ffi@0.0.1`](https://crates.io/crates/rune-vk-ffi/0.0.1)
- [`rune-wayland@0.0.1`](https://crates.io/crates/rune-wayland/0.0.1)
- [`rune-webp@0.1.0`](https://crates.io/crates/rune-webp/0.1.0)
- [`rune-wgsl@0.0.1`](https://crates.io/crates/rune-wgsl/0.0.1)
- [`rune-wgsl-gpu@0.0.1`](https://crates.io/crates/rune-wgsl-gpu/0.0.1)
- [`rune-win-com@0.0.1`](https://crates.io/crates/rune-win-com/0.0.1)
- [`rune-win32@0.1.0`](https://crates.io/crates/rune-win32/0.1.0)
- [`rune-window@0.0.1`](https://crates.io/crates/rune-window/0.0.1)
- [`rune-x11@0.0.1`](https://crates.io/crates/rune-x11/0.0.1)
- [`rune-xkb@0.1.0`](https://crates.io/crates/rune-xkb/0.1.0)
- [`rusqlite@0.43.0`](https://crates.io/crates/rusqlite/0.43.0)
- [`simd-adler32@0.3.10`](https://crates.io/crates/simd-adler32/0.3.10)
- [`slab@0.4.12`](https://crates.io/crates/slab/0.4.12)
- [`sqlite-wasm-rs@0.6.3`](https://crates.io/crates/sqlite-wasm-rs/0.6.3)
- [`vswhom@0.1.0`](https://crates.io/crates/vswhom/0.1.0)
- [`vswhom-sys@0.1.3`](https://crates.io/crates/vswhom-sys/0.1.3)
- [`winnow@1.0.4`](https://crates.io/crates/winnow/1.0.4)
- [`winreg@0.56.0`](https://crates.io/crates/winreg/0.56.0)
- [`zmij@1.0.23`](https://crates.io/crates/zmij/1.0.23)
### Apache-2.0 OR MIT (4)
- [`equivalent@1.0.2`](https://crates.io/crates/equivalent/1.0.2)
- [`indexmap@2.14.2`](https://crates.io/crates/indexmap/2.14.2)
- [`pin-project-lite@0.2.19`](https://crates.io/crates/pin-project-lite/0.2.19)
- [`zeroize@1.9.2`](https://crates.io/crates/zeroize/1.9.2)
### MIT/Apache-2.0 (3)
- [`fallible-iterator@0.3.0`](https://crates.io/crates/fallible-iterator/0.3.0)
- [`fallible-streaming-iterator@0.1.9`](https://crates.io/crates/fallible-streaming-iterator/0.1.9)
- [`vcpkg@0.2.15`](https://crates.io/crates/vcpkg/0.2.15)
### 0BSD (2)
- [`doctest-file@1.1.1`](https://crates.io/crates/doctest-file/1.1.1)
- [`recvmsg@1.0.0`](https://crates.io/crates/recvmsg/1.0.0)
### ISC (2)
- [`rustls-webpki@0.103.17`](https://crates.io/crates/rustls-webpki/0.103.17)
- [`untrusted@0.9.0`](https://crates.io/crates/untrusted/0.9.0)
### Unlicense OR MIT (2)
- [`aho-corasick@1.1.5`](https://crates.io/crates/aho-corasick/1.1.5)
- [`memchr@2.8.3`](https://crates.io/crates/memchr/2.8.3)
### Zlib (2)
- [`foldhash@0.2.0`](https://crates.io/crates/foldhash/0.2.0)
- [`zlib-rs@0.6.9`](https://crates.io/crates/zlib-rs/0.6.9)
### (MIT OR Apache-2.0) AND Unicode-3.0 (1)
- [`unicode-ident@1.0.26`](https://crates.io/crates/unicode-ident/1.0.26)
### 0BSD OR Apache-2.0 (1)
- [`interprocess@2.4.11`](https://crates.io/crates/interprocess/2.4.11)
### 0BSD OR MIT OR Apache-2.0 (1)
- [`adler2@2.0.1`](https://crates.io/crates/adler2/2.0.1)
### Apache-2.0 AND ISC (1)
- [`ring@0.17.14`](https://crates.io/crates/ring/0.17.14)
### Apache-2.0 OR ISC OR MIT (1)
- [`rustls@0.23.49`](https://crates.io/crates/rustls/0.23.49)
### Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT (1)
- [`wasi@0.11.1+wasi-snapshot-preview1`](https://crates.io/crates/wasi/0.11.1+wasi-snapshot-preview1)
### BSD-3-Clause (1)
- [`subtle@2.6.1`](https://crates.io/crates/subtle/2.6.1)
### CC0-1.0 OR MIT-0 OR Apache-2.0 (1)
- [`dunce@1.0.5`](https://crates.io/crates/dunce/1.0.5)
### CDLA-Permissive-2.0 (1)
- [`webpki-roots@1.0.12`](https://crates.io/crates/webpki-roots/1.0.12)
### ISC AND (Apache-2.0 OR ISC) (1)
- [`aws-lc-rs@1.20.0`](https://crates.io/crates/aws-lc-rs/1.20.0)
### ISC AND (Apache-2.0 OR ISC) AND Apache-2.0 AND MIT AND BSD-3-Clause AND (Apache-2.0 OR ISC OR MIT) AND (Apache-2.0 OR ISC OR MIT-0) (1)
- [`aws-lc-sys@0.48.0`](https://crates.io/crates/aws-lc-sys/0.48.0)
### MIT AND BSD-3-Clause (1)
- [`rune-svg@0.0.1`](https://crates.io/crates/rune-svg/0.0.1)
### MIT AND OFL-1.1 (1)
- [`rune-text-fonts@0.0.1`](https://crates.io/crates/rune-text-fonts/0.0.1)
### MIT OR Apache-2.0 OR LGPL-2.1-or-later (1)
- [`r-efi@6.0.0`](https://crates.io/crates/r-efi/6.0.0)
### MIT OR Apache-2.0 OR Zlib (1)
- [`raw-window-handle@0.6.2`](https://crates.io/crates/raw-window-handle/0.6.2)
### MIT OR Zlib OR Apache-2.0 (1)
- [`miniz_oxide@0.9.1`](https://crates.io/crates/miniz_oxide/0.9.1)
### Zlib OR Apache-2.0 OR MIT (1)
- [`bytemuck@1.25.2`](https://crates.io/crates/bytemuck/1.25.2)
## 2b. Licenses worth calling out by name

- Rune and rune-kit (MIT) - the UI framework the app is built
  on (`https://github.com/anomalyco/rune`, pinned at rev
  `080b6271e3f0d3e15b2d7c0a718265217a6a8084` by the `rune` entries in
  `Cargo.toml`; the crates.io version rows above are `0.0.1`/`0.1.0`
  placeholders).
- Rune's embedded fonts (`rune-text-fonts`, MIT AND OFL-1.1): Inter and
  IBM Plex Mono are bundled under SIL Open Font License 1.1, copied verbatim
  into `licenses/Inter-LICENSE.txt` and `licenses/IBMPlexMono-LICENSE.txt`.
- `rune-svg` (MIT) carries Skia-derived code under BSD-3-Clause, copied into
  `licenses/rune-svg-LICENSE-BSD-3-CLAUSE.txt`.
- `ureq` (MIT OR Apache-2.0) with `ureq-proto` - the subscription/update
  HTTP client (`https://crates.io/crates/ureq/3.6.0`).
- `rusqlite` (MIT) with the `bundled` feature - compiles SQLite (public
  domain) into `manyproxy.exe`; SQLite's own copyright statement
  (`https://www.sqlite.org/copyright.html`) and
  `rusqlite`'s crate page (`https://crates.io/crates/rusqlite/0.43.0`) say the rest.
- License strings above are recorded **verbatim** from the crates.io registry
  manifests. Some crates declare non-canonical spellings (`MIT/Apache-2.0`,
  `Apache-2.0/MIT`, `MIT / Apache-2.0`) that this file does NOT normalize,
  resolve, or interpret — see the limitations section at the bottom.

## 3. Bundled engine (fetched by the release workflow, not by the app)

This is a prebuilt upstream release binary placed beside `manyproxy.exe`.
The app never fetches it (`PACKAGING.md`, `assert_no_system_mutation`
family); the release workflow — running as the maintainer's CI — copies it
from the official upstream URL below:

| Engine (file in the ZIP) | Upstream project | Version pinned | License | License text in this bundle |
| ------------------------ | ---------------- | -------------- | ------- | -------------------------- |
| `mihomo.exe` | MetaCubeX/mihomo | `1.19.34` | GNU General Public License v3.0 (GPL-3.0) | `licenses/GPL-3.0.txt` |

Engine detail — exact upstream source, release asset, and license URL:

- `mihomo.exe`
  - License name: GNU General Public License v3.0 (GPL-3.0). The upstream
    `README.md` at the pinned tag states: "This software is released under
    the GPL-3.0 license." The license text is the unmodified GNU GPL v3.0.
  - Exact upstream source: `https://github.com/MetaCubeX/mihomo/tree/v1.19.34`.
  - Bundled binary assets (one per platform row the workflow builds):
    - windows-amd64: `https://github.com/MetaCubeX/mihomo/releases/download/v1.19.34/mihomo-windows-amd64-compatible-v1.19.34.zip`
    - windows-arm64: `https://github.com/MetaCubeX/mihomo/releases/download/v1.19.34/mihomo-windows-arm64-v1.19.34.zip`
  - Upstream license file: `https://github.com/MetaCubeX/mihomo/blob/v1.19.34/LICENSE`.
  - License text in this bundle: `licenses/GPL-3.0.txt` (verbatim copy of
    `https://www.gnu.org/licenses/gpl-3.0.txt`, 35,149 bytes).

The license text in `licenses/` was fetched from the canonical publisher
above and carries its title line; it was checked as plain text (no HTML) and
is not edited or condensed. The bundle contains the upstream binary, not its
source code — the exact tagged source tree is the URL listed above, and
`vendor.tar.gz` in the same upstream release carries the vendored
dependencies for that tag.

The pinned version is recorded in `.github/workflows/release.yml` and
`.github/workflows/live.yml`, and the digest of each downloaded asset is
pinned in `pins/sidecars.sha256`. The release workflow checks every asset
against its committed digest before it extracts or runs anything. The mihomo
release publishes no checksum asset, so for every asset the committed digest
is the only check; each was matched against the `digest` GitHub records on
the asset before it was committed. The engine's `-v` output is printed as
evidence; it is not what proves which binary was fetched.

## 4. How this file resolves and regenerates

- Registry metadata date: 2026-12-23.
- Regeneration (`cargo metadata --locked --format-version 1`, then group the
  verbatim `license` field per package and list each crate at its exact
  `name@version`): rerun the steps above after any `Cargo.lock` change and
  commit the updated file; the release workflow merely copies this file into
  the ZIP.

## 5. Honest limitations of this generated list

- `Cargo.lock` itself carries no license data; the short-form list reads the
  `license` field of the crates.io registry manifest for each locked
  package. A crate whose upstream edits its license metadata later, or a
  lockfile bump without regenerating this section, drifts out of date — the
  regeneration step above is the only sync mechanism this repo provides.
- The `license` field is author-declared free text, NOT machine-normalized
  SPDX. Equivalent-but-spelled-differently entries (`MIT OR Apache-2.0` vs
  `MIT/Apache-2.0` vs `Apache-2.0/MIT`) stay separate blocks verbatim;
  expressions are not legally interpreted (no per-option resolution of
  `OR`/`AND`, no checked `only-or-later` claims).
- No crate license *text* is reproduced here; each block links the canonical
  URL where the applicable text lives. This list is attribution, not legal
  advice.
- The texts under `licenses/` cover the bundled engine and the fonts and SVG
  code Rune embeds; they are not a license for the manyproxy application.
  Nothing in this file grants or implies a license for the manyproxy
  application itself: this repository has no `LICENSE` file, the crate manifest
  declares no `license` field, and that choice belongs to the project owner.
- The bundled engine is a GPL-3.0 binary; its corresponding source is the
  exact tagged upstream repository listed in section 3.
  No source code is bundled in the ZIP.

//! Generates the message catalogue from `locales/` (`rune_i18n::codegen::generate`).

use std::env;
use std::path::Path;

fn main() {
    let manifest_dir = env::var_os("CARGO_MANIFEST_DIR").unwrap_or_default();
    let out_dir = env::var_os("OUT_DIR").unwrap_or_default();
    let locales = Path::new(&manifest_dir).join("locales");
    if let Err(error) = rune_i18n::codegen::generate(&locales, Path::new(&out_dir)) {
        // A catalog that does not parse must stop the build, not ship an empty one.
        panic!("locales: {error}");
    }
}

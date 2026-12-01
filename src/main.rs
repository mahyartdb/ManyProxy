#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // The UI is being rebuilt on Rune. Until it lands the app starts, says so, and exits.
    eprintln!("ManyProxy's interface is being rebuilt; this build has no window yet.");
}

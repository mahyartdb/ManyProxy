#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::io::Write as _;
use std::path::Path;

fn crash_file_name() -> String {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or(0);
    format!("manyproxy-crash-{stamp}.txt")
}

fn write_crash_report(path: &Path, report: &str) -> std::io::Result<()> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    file.write_all(report.as_bytes())
}

fn install_crash_hook() {
    let previous_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let mut report = format!("panic: {info}\n");
        report.push_str(&format!(
            "backtrace:\n{}\n",
            std::backtrace::Backtrace::force_capture()
        ));
        let file_name = crash_file_name();
        let path = manyproxy_core::store::app_data_dir().join(&file_name);
        if write_crash_report(&path, &report).is_err() {
            // A panic before the first store open has no `data\` yet; fall
            // back beside the exe. Both failures stay silent so the hook
            // itself never panics.
            if let Some(app_dir) = manyproxy_core::engine::current_app_dir() {
                let _ = write_crash_report(&app_dir.join(&file_name), &report);
            }
        }
        previous_hook(info);
    }));
}

fn main() {
    install_crash_hook();
    // Windows loads the embedded ICO resource per window at the size it
    // shows, so the title bar, taskbar and Alt+Tab never decode or resize
    // pixels at launch. Resource id 1 is build.rs's `1 ICON "assets/icon.ico"`.
    #[cfg(target_os = "windows")]
    rune::set_app_icon_resource(1);
    // Elsewhere the icon is image bytes handed to Rune before the first
    // window: the Dock and app switcher on macOS, the window's own on Linux.
    // The PNG is the 256 px frame of the same ICO, so every platform shows
    // one mark. A headless run sets nothing, and bytes the platform cannot
    // read cost the icon, never the window: said on stderr, not panicked on.
    #[cfg(not(target_os = "windows"))]
    if let Err(error) = rune::set_app_icon(include_bytes!("../assets/icon.png")) {
        eprintln!("ManyProxy: window icon not set ({error})");
    }
    manyproxy_ui::run();
}

#[cfg(test)]
mod tests {
    use super::write_crash_report;

    #[test]
    fn crash_report_creates_missing_directory() {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|elapsed| elapsed.as_nanos())
            .unwrap_or(0);
        let root = std::env::temp_dir().join(format!(
            "manyproxy-crash-test-{}-{stamp}",
            std::process::id()
        ));
        let path = root.join("nested").join("dir").join("crash.txt");
        let report = "panic: test panic\nbacktrace:\nframe 0\n";

        write_crash_report(&path, report).expect("report writes into missing dir");
        let written = std::fs::read_to_string(&path).expect("report reads back");
        let _ = std::fs::remove_dir_all(&root);

        assert_eq!(written, report);
    }
}

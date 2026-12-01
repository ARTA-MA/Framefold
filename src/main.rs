#![cfg_attr(windows, windows_subsystem = "windows")]
#[cfg(windows)]
mod desktop;
#[cfg(any(windows, test))]
mod gpu;
mod media;
#[cfg(windows)]
fn main() {
    if let Err(e) = desktop::open() {
        rfd::MessageDialog::new()
            .set_title("Framefold could not open")
            .set_description(format!(
                "Check that Microsoft Edge WebView2 Runtime is installed.\n\n{e}"
            ))
            .show();
    }
}
#[cfg(not(windows))]
fn main() {
    eprintln!("Framefold's desktop interface runs on Windows.");
}

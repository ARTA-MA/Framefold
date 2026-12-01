// GNU Windows builds import the Microsoft loader DLL. Unpack it beside the GUI
// in a unique process-private folder. The normal MSVC build is already one EXE.
#![cfg_attr(windows, windows_subsystem = "windows")]
#[cfg(windows)]
fn launch() -> std::io::Result<()> {
    use std::{env, fs, process::Command};
    let tmp = tempfile::Builder::new().prefix("Framefold-").tempdir()?;
    let gui = tmp.path().join("Framefold.Desktop.exe");
    fs::write(&gui, include_bytes!(env!("FRAMEFOLD_GUI")))?;
    fs::write(
        tmp.path().join("WebView2Loader.dll"),
        include_bytes!(env!("FRAMEFOLD_LOADER")),
    )?;
    let exe = env::current_exe()?;
    let status = Command::new(gui)
        .env("FRAMEFOLD_BIN_DIR", exe.parent().unwrap())
        .args(env::args_os().skip(1))
        .status()?;
    if status.success() {
        Ok(())
    } else {
        Err(std::io::Error::other(format!(
            "Desktop process exited with {status}"
        )))
    }
}
#[cfg(windows)]
fn main() {
    if let Err(e) = launch() {
        rfd::MessageDialog::new()
            .set_title("Framefold")
            .set_description(format!("Could not start the application.\n\n{e}"))
            .show();
    }
}
#[cfg(not(windows))]
fn main() {}

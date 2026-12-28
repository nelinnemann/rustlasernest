//! LaserNest entry point: desktop GUI by default, CLI batch mode with
//! `--source` / `--cli`.
use clap::Parser;

use lasernest::cli::{run, Cli};

fn main() {
    let cli = Cli::parse();
    let batch_mode = cli.cli || cli.source.is_some();
    if batch_mode {
        std::process::exit(run(&cli));
    }

    #[cfg(windows)]
    hide_console_if_owned();

    if let Err(error) = lasernest::app::run() {
        eprintln!("LaserNest desktop UI could not start: {error}");
        #[cfg(windows)]
        gui_error_dialog(&format!(
            "LaserNest could not start the desktop UI:\n{error}"
        ));
        std::process::exit(1);
    }
}

/// Hide the console window when the GUI was started by double-clicking the
/// executable (the process owns its console).  When launched from an existing
/// terminal, leave that terminal alone.
#[cfg(windows)]
fn hide_console_if_owned() {
    use windows_sys::Win32::System::Console::{GetConsoleProcessList, GetConsoleWindow};
    use windows_sys::Win32::UI::WindowsAndMessaging::{ShowWindow, SW_HIDE};
    unsafe {
        let hwnd = GetConsoleWindow();
        if hwnd.is_null() {
            return;
        }
        let mut pids = [0u32; 4];
        let count = GetConsoleProcessList(pids.as_mut_ptr(), pids.len() as u32);
        if count <= 1 {
            ShowWindow(hwnd, SW_HIDE);
        }
    }
}

#[cfg(windows)]
fn gui_error_dialog(message: &str) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};
    let title: Vec<u16> = "LaserNest"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let text: Vec<u16> = message.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            text.as_ptr(),
            title.as_ptr(),
            MB_OK | MB_ICONERROR,
        );
    }
}

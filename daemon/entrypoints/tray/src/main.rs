#![cfg_attr(windows, windows_subsystem = "windows")]

//! The tray of the Windows package (design.md §9.4, §9.5).

#[cfg(windows)]
mod windows;

fn main() -> std::process::ExitCode {
    #[cfg(windows)]
    {
        windows::run()
    }

    #[cfg(not(windows))]
    {
        // The package exists only for Windows; a build elsewhere is a mistake, not a program to run.
        eprintln!("pxna.exe is the tray of the Windows package; this build has no tray.");
        std::process::ExitCode::FAILURE
    }
}

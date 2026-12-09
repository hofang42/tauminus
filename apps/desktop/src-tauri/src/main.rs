// SPDX-FileCopyrightText: 2026 Tauminus contributors
// SPDX-License-Identifier: GPL-3.0-or-later

// Release builds on Windows run without a console window.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() -> anyhow::Result<()> {
    #[cfg(target_os = "linux")]
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("worker")) {
        let args = std::env::args().skip(1).take(4).collect::<Vec<_>>();
        print!("{}", tauminus_cli::worker_command(&args)?);
        return Ok(());
    }
    tauminus_desktop_lib::run()
}

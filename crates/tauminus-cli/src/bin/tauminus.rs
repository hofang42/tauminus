// SPDX-FileCopyrightText: 2026 Tauminus contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Foreground agent commands. The socket path locates the parent receiver. Its native
//! PTY identity check grants access; the CLI never sends a parent, project, host or mode.

fn main() -> std::process::ExitCode {
    #[cfg(target_os = "linux")]
    let result =
        tauminus_cli::worker_command(&std::env::args().skip(1).take(5).collect::<Vec<_>>());
    #[cfg(not(target_os = "linux"))]
    let result = Err::<String, _>("This platform has no authenticated foreground worker channel.");
    match result {
        Ok(reply) => {
            print!("{reply}");
            std::process::ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{error}");
            std::process::ExitCode::FAILURE
        }
    }
}

// SPDX-FileCopyrightText: 2026 Tauminus contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Foreground agent commands. The socket path locates the parent receiver. Its native
//! PTY identity check grants access; the CLI never sends a parent, project, host or mode.

pub fn worker_command(args: &[String]) -> std::io::Result<String> {
    use std::io::{Error, ErrorKind, Read, Write};
    use std::net::Shutdown;
    use std::os::unix::net::UnixStream;
    use std::time::Duration;
    let task = |name: &str| {
        !name.is_empty()
            && name.len() <= 64
            && name.as_bytes()[0].is_ascii_alphanumeric()
            && name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    };
    let known = |cli: &str| matches!(cli, "claude-code" | "codex" | "opencode" | "gemini-cli");
    let request = match args {
        [worker, fan_out, count, prompt]
            if worker == "worker"
                && fan_out == "fan-out"
                && matches!(count.as_str(), "2" | "3" | "4")
                && !prompt.trim().is_empty()
                && prompt.len() <= 4096
                && !prompt.chars().any(char::is_control) =>
        {
            format!("fan-out {count}\n{prompt}\n")
        }
        [worker, status] if worker == "worker" && status == "status" => "status\n".to_owned(),
        [worktree, create, name] if worktree == "task" && create == "create" && task(name) => {
            format!("create {name}\n")
        }
        [worker, start, cli] if worker == "worker" && start == "start" && known(cli) => {
            format!("start {cli}\n")
        }
        [worker, start, cli, name]
            if worker == "worker" && start == "start" && known(cli) && task(name) =>
        {
            format!("start {cli} {name}\n")
        }
        _ => {
            return Err(Error::new(
                ErrorKind::InvalidInput,
                "usage: tauminus task create <name> | tauminus worker status | tauminus worker start <agent> [new-task-name] | tauminus worker fan-out <2-4> <prompt>",
            ));
        }
    };
    let address = std::env::var_os("TAUMINUS_PARENT_SOCKET")
        .ok_or_else(|| Error::other("This run has no orchestration channel."))?;
    let mut socket = UnixStream::connect(address)?;
    socket.set_read_timeout(Some(Duration::from_secs(660)))?;
    socket.set_write_timeout(Some(Duration::from_secs(2)))?;
    socket.write_all(request.as_bytes())?;
    socket.shutdown(Shutdown::Write)?;
    let mut response = String::new();
    socket.take(4096).read_to_string(&mut response)?;
    if response == "ok\n" || response.starts_with("ok ") {
        Ok(response)
    } else {
        Err(Error::other(
            response
                .strip_prefix("error ")
                .unwrap_or("Parent refused the request.")
                .trim()
                .to_owned(),
        ))
    }
}

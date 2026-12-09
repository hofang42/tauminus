// SPDX-FileCopyrightText: 2026 Tauminus contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use std::process::{Command, Output};

use super::{REPORT_MARKERS, REPORT_PASSPHRASE, Scratch, keygen};

pub(super) const COMPLETE: &str =
    "SFTP reconnect receiver verified destination bytes and completion";

#[expect(
    clippy::disallowed_methods,
    reason = "the synchronous parent waits for the isolated libtest receiver and both pipes"
)]
fn capture(case: &str) -> Output {
    Command::new(std::env::current_exe().expect("locate the SFTP test binary"))
        .args(["--ignored", "--exact", case, "--nocapture"])
        .output()
        .expect("start the fixture receiver")
}

pub(super) fn run() {
    let output = capture("sftp_report_receiver");
    if let Err(reason) = check(&output) {
        panic!("SFTP reconnect receiver: {reason} ({})", output.status);
    }
}

fn check_markers(output: &Output) -> Result<(), &'static str> {
    for (bytes, error) in [
        (&output.stdout, "fixture marker on stdout"),
        (&output.stderr, "fixture marker on stderr"),
    ] {
        if REPORT_MARKERS.iter().any(|marker| {
            bytes
                .windows(marker.len())
                .any(|window| window == marker.as_bytes())
        }) {
            return Err(error);
        }
    }
    Ok(())
}

fn check(output: &Output) -> Result<(), &'static str> {
    check_markers(output)?;
    if !output.status.success() {
        return Err("fixture failed");
    }
    if !output
        .stderr
        .split(|&byte| byte == b'\n')
        .any(|line| line == COMPLETE.as_bytes())
    {
        return Err("missing completion receipt");
    }
    Ok(())
}

#[test]
fn checks_both_streams_and_requires_the_completed_receiver() {
    use std::os::unix::process::ExitStatusExt as _;
    use std::process::ExitStatus;

    let mut output = Output {
        status: ExitStatus::from_raw(0),
        stdout: b"test result: ok. 1 passed; 0 failed".to_vec(),
        stderr: Vec::new(),
    };
    assert_eq!(check(&output), Err("missing completion receipt"));
    output.stderr = format!("{COMPLETE}\n").into_bytes();
    assert_eq!(check(&output), Ok(()));
    for marker in REPORT_MARKERS {
        let mut out = output.clone();
        out.stdout.extend_from_slice(marker.as_bytes());
        assert_eq!(check(&out), Err("fixture marker on stdout"));
        let mut err = output.clone();
        err.stderr.extend_from_slice(marker.as_bytes());
        assert_eq!(check(&err), Err("fixture marker on stderr"));
    }
    output.status = ExitStatus::from_raw(1 << 8);
    assert_eq!(check(&output), Err("fixture failed"));
}

#[test]
fn failed_key_generation_reports_status_without_its_arguments() {
    let output = capture("report_output::keygen_failure_receiver");
    check_markers(&output).expect("key generation diagnostic must be public");
    assert!(output.status.success(), "unexpected key generation result");
    assert!(
        output
            .stderr
            .split(|&byte| byte == b'\n')
            .any(|line| line.starts_with(b"ssh-keygen failed: exit status: ")),
        "missing key generation failure status"
    );
}

#[test]
#[ignore = "the key generation diagnostic test captures this failure"]
#[should_panic(expected = "ssh-keygen failed: ")]
fn keygen_failure_receiver() {
    let scratch = Scratch::new("keygen-diagnostic");
    keygen(
        &scratch.0,
        &[
            "-q",
            "-t",
            "ed25519",
            "-N",
            REPORT_PASSPHRASE,
            "-f",
            "missing/id",
        ],
    );
}

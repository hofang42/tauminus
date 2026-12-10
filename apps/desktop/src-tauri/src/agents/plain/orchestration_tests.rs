// SPDX-FileCopyrightText: 2026 Tauminus contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use std::fs;
use std::io::{Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::json;
use tauminus_app::ports::{BoxFuture, HelperLocator};
use tauminus_app::preflight::InventoryStore;
use tauminus_domain::HostRef;
use tauminus_domain::preflight::{CheckStatus, Discovery, HostInventory, ProbeResult, SignIn};
use tauri::Manager;

use super::posix_literal;
use crate::ipc_tests::{app_with_builder, call};

#[test]
fn parent_cli() {
    let Some(report) = std::env::var_os("TAUMINUS_WORKER_TEST_REPORT") else {
        return;
    };
    let name = report.to_str().unwrap();
    let args = match name {
        "task-only" | "task-at-limit" | "revoked-task" => vec!["task".into(), "create".into(), name.into()],
        "missing-cli" => vec!["worker".into(), "start".into(), "claude-code".into(), name.into()],
        "fanout" => vec![
            "worker".into(),
            "fan-out".into(),
            "2".into(),
            "--model literal prompt with spaces".into(),
        ],
        "exit-status" => vec!["worker".into(), "status".into()],
        _ => vec!["worker".into(), "start".into(), "codex".into(), name.into()],
    };
    let result = if let Some(bin) = std::env::var_os("TAUMINUS_TEST_WORKER_BINARY") {
        let out = std::process::Command::new(bin)
            .args(&args)
            .output()
            .unwrap();
        if out.status.success() {
            Ok(String::from_utf8(out.stdout).unwrap())
        } else {
            Err(std::io::Error::other(
                String::from_utf8(out.stderr).unwrap(),
            ))
        }
    } else {
        tauminus_cli::worker_command(&args)
    };
    fs::write(report, result.unwrap_or_else(|e| format!("refused {e}"))).unwrap();
}

fn observed(path: &Path) -> String {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        if let Ok(bytes) = fs::read_to_string(path)
            && !bytes.is_empty()
        {
            return bytes;
        }
        assert!(
            Instant::now() < deadline,
            "no observation at {}",
            path.display()
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

struct FixtureHelper(PathBuf);
impl HelperLocator for FixtureHelper {
    fn path<'a>(&'a self, host: &'a HostRef) -> BoxFuture<'a, Option<String>> {
        Box::pin(async { (*host == HostRef::Local).then(|| self.0.to_str().unwrap().to_owned()) })
    }
}

#[test]
fn orchestration_foreground_command_starts_one_scoped_worker_and_revokes_the_live_parent() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("repo");
    fs::create_dir(&root).unwrap();
    for args in [
        vec!["init", "--quiet"],
        vec![
            "-c",
            "user.email=test@localhost",
            "-c",
            "user.name=Test",
            "commit",
            "--allow-empty",
            "--quiet",
            "-m",
            "seed",
        ],
        vec![
            "config",
            "--local",
            "tauminus.worktreeSetup",
            r#"["/usr/bin/touch","setup-observed"]"#,
        ],
    ] {
        assert!(
            std::process::Command::new("git")
                .args(args)
                .current_dir(&root)
                .status()
                .unwrap()
                .success()
        );
    }
    let helper = directory.path().join("benign-helper");
    let test_bin = posix_literal(std::env::current_exe().unwrap().to_str().unwrap());
    let observed_workers = posix_literal(directory.path().join("worker-folders").to_str().unwrap());
    fs::write(&helper, format!(r#"#!/bin/sh
if [ -z "$TAUMINUS_PARENT_SOCKET" ]; then
  pwd -P >> {observed_workers}
  for arg in "$@"; do printf '%s\n' "$arg" >> worker-arguments; done
  read -r finish
elif [ -f finish-parent ]; then
  printf '%s\n' "$TAUMINUS_PARENT_SOCKET" > exit-endpoint
  TAUMINUS_WORKER_TEST_REPORT=exit-status {test_bin} --exact agents::plain::orchestration_tests::parent_cli
  while [ ! -f allow-exit ]; do sleep 0.02; done
else
  printf '%s\n' "$TAUMINUS_PARENT_SOCKET" > endpoint
  for name in replacement missing-cli task-only first second third fourth task-at-limit fifth after fanout changed revoked revoked-task; do
    while [ ! -f "allow-$name" ]; do sleep 0.02; done
    TAUMINUS_WORKER_TEST_REPORT="$name" {test_bin} --exact agents::plain::orchestration_tests::parent_cli
  done
  read -r finish
fi
"#)).unwrap();
    fs::set_permissions(&helper, fs::Permissions::from_mode(0o700)).unwrap();
    struct SetupConsent;
    impl crate::agents::FullAccessConsent for SetupConsent {
        fn approve(&self, _: String) -> BoxFuture<'_, bool> {
            Box::pin(async { false })
        }
        fn approve_setup(&self, _: String, commands: Vec<Vec<String>>) -> BoxFuture<'_, bool> {
            Box::pin(async move {
                commands
                    == vec![vec![
                        "/usr/bin/touch".to_string(),
                        "setup-observed".to_string(),
                    ]]
            })
        }
    }
    let builder = tauri::test::mock_builder()
        .channel_interceptor(|_, _, _, _| true)
        .manage(Arc::new(SetupConsent) as Arc<dyn crate::agents::FullAccessConsent>)
        .manage(Arc::new(FixtureHelper(helper)) as Arc<dyn HelperLocator>);
    let (app, _scratch) = app_with_builder("foreground-orchestration", |_| {}, builder);
    let project = call(
        &app,
        "project_add",
        json!({"input":{"path": root.to_str().unwrap()}}),
    )
    .unwrap()["added"]
        .clone();
    let db = app.state::<crate::settings::StateDb>();
    let inventory = tauminus_store::preflight::StateInventory::new(db.store.clone().unwrap());
    tauri::async_runtime::block_on(inventory.put(
        &HostRef::Local,
        &HostInventory {
            probes: vec![ProbeResult {
                group: "codex".into(),
                status: CheckStatus::Found,
                reason: None,
                checked_ms: 1,
                observed_ms: Some(1),
                data: vec![Discovery {
                    name: "codex".into(),
                    path: "/inert/codex".into(),
                    version: Some("0.174.0".into()),
                    signed_in: SignIn::Unknown,
                    login: false,
                    args: vec![],
                    observed_ms: Some(1),
                }],
            }],
            ..HostInventory::default()
        },
        1,
    ))
    .unwrap();
    let args = |folder: &str| {
        json!({
            "request": {"cli":"codex","args":[],"projectId":project["id"],"folder":folder,"orchestration":true},
            "size":{"cols":80,"rows":24},"onOutput":"__CHANNEL__:1","onExit":"__CHANNEL__:2"
        })
    };
    assert!(
        call(
            &app,
            "agent_open_plain",
            args(directory.path().to_str().unwrap())
        )
        .is_err()
    );
    let opened = call(&app, "agent_open_plain", args(root.to_str().unwrap())).unwrap();
    let address = observed(&root.join("endpoint"));
    let mut outside = std::os::unix::net::UnixStream::connect(address.trim()).unwrap();
    outside
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    let _ = outside.write_all(b"start codex\n");
    let _ = outside.shutdown(std::net::Shutdown::Write);
    let mut bytes = Vec::new();
    let _ = outside.read_to_end(&mut bytes);
    assert!(bytes.is_empty() && !root.join("workers").exists());
    let moved = directory.path().join("original");
    fs::rename(&root, &moved).unwrap();
    fs::create_dir(&root).unwrap();
    fs::write(moved.join("allow-replacement"), []).unwrap();
    assert!(observed(&moved.join("replacement")).starts_with("refused "));
    assert!(!root.join("workers").exists() && !moved.join("workers").exists());
    fs::remove_dir(&root).unwrap();
    fs::rename(&moved, &root).unwrap();
    let directory_of = |name: &str| directory.path().join(format!("repo-task-{name}"));
    let run = |name: &str| {
        fs::write(root.join(format!("allow-{name}")), []).unwrap();
        observed(&root.join(name))
    };
    let missing = run("missing-cli");
    assert!(missing.contains("the agent CLIs of this host could not be checked"), "{missing}");
    assert!(!directory_of("missing-cli").exists());
    assert_eq!(run("task-only"), "ok task/task-only\n");
    assert!(directory_of("task-only").join("setup-observed").is_file());
    for name in ["first", "second", "third", "fourth"] {
        assert_eq!(run(name), format!("ok task/{name}\n"));
        assert!(directory_of(name).join("setup-observed").is_file());
    }
    assert_eq!(run("task-at-limit"), "ok task/task-at-limit\n");
    assert!(directory_of("task-at-limit").join("setup-observed").is_file());
    let fifth = run("fifth");
    assert!(
        fifth.starts_with("refused ") && fifth.contains("limit"),
        "{fifth}"
    );
    assert!(!directory_of("fifth").exists());
    let sessions = app.state::<Arc<tauminus_app::SessionManager>>();
    let agents = app.state::<super::AgentsState>();
    let workers: Vec<_> = agents
        .sessions
        .rows()
        .into_iter()
        .filter(|row| row.orchestration_stream.is_none())
        .collect();
    assert_eq!(workers.len(), 4);
    for worker in &workers {
        assert_eq!(worker.key.host, HostRef::Local);
        assert_eq!(
            worker.project.as_ref().map(|id| id.as_str()),
            project["id"].as_str()
        );
        assert_eq!(
            worker.launch_mode,
            Some(tauminus_domain::agent_launch::AgentMode::Supervised)
        );
    }
    let stream = workers[0].attached.unwrap();
    sessions.close(stream).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while agents
        .sessions
        .rows()
        .iter()
        .any(|row| row.attached == Some(stream))
    {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(run("after"), "ok task/after\n");
    let deadline = Instant::now() + Duration::from_secs(10);
    let folders = loop {
        let folders = observed(&directory.path().join("worker-folders"));
        if folders.lines().count() == 5 {
            break folders;
        }
        assert!(
            Instant::now() < deadline,
            "missing worker output: {folders:?}"
        );
        std::thread::sleep(Duration::from_millis(20));
    };
    let actual = folders
        .lines()
        .map(PathBuf::from)
        .collect::<std::collections::BTreeSet<_>>();
    let expected: std::collections::BTreeSet<PathBuf> =
        ["first", "second", "third", "fourth", "after"]
            .map(directory_of)
            .into_iter()
            .collect();
    assert_eq!(actual, expected);
    let running: Vec<_> = agents
        .sessions
        .rows()
        .into_iter()
        .filter(|row| row.orchestration_stream.is_none())
        .filter_map(|row| row.attached)
        .collect();
    assert_eq!(running.len(), 4);
    for stream in &running {
        sessions.close(*stream).unwrap();
    }
    let deadline = Instant::now() + Duration::from_secs(10);
    while agents
        .sessions
        .rows()
        .iter()
        .any(|row| row.attached.is_some_and(|id| running.contains(&id)))
    {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(20));
    }
    let fanned = run("fanout");
    let names: Vec<_> = fanned
        .strip_prefix("ok ")
        .expect(&fanned)
        .split_whitespace()
        .map(|branch| branch.strip_prefix("task/").unwrap())
        .collect();
    assert_eq!(names.len(), 2);
    assert_ne!(names[0], names[1]);
    for name in names {
        let args = observed(&directory_of(name).join("worker-arguments"));
        assert!(
            args.lines()
                .any(|line| line == "--model literal prompt with spaces"),
            "{args:?}"
        );
    }
    assert!(
        std::process::Command::new("git")
            .args([
                "config",
                "--local",
                "tauminus.worktreeSetup",
                r#"["/usr/bin/touch","changed-command-ran"]"#
            ])
            .current_dir(&root)
            .status()
            .unwrap()
            .success()
    );
    assert!(run("changed").starts_with("refused "));
    assert!(!directory_of("changed").exists());

    assert!(
        std::process::Command::new("git")
            .args([
                "config",
                "--local",
                "tauminus.worktreeSetup",
                r#"["/usr/bin/touch","setup-observed"]"#
            ])
            .current_dir(&root)
            .status()
            .unwrap()
            .success()
    );
    assert_eq!(
        call(
            &app,
            "agent_revoke_orchestration",
            json!({"session": opened["session"]})
        )
        .unwrap(),
        true
    );
    assert_eq!(
        call(
            &app,
            "agent_revoke_orchestration",
            json!({"session": opened["session"]})
        )
        .unwrap(),
        false
    );
    assert!(run("revoked").starts_with("refused "));
    assert!(!directory_of("revoked").exists());
    assert!(run("revoked-task").starts_with("refused "));
    assert!(!directory_of("revoked-task").exists());
    fs::write(root.join("finish-parent"), []).unwrap();
    let exited = call(&app, "agent_open_plain", args(root.to_str().unwrap())).unwrap();
    let exit_address = observed(&root.join("exit-endpoint"));
    assert!(observed(&root.join("exit-status")).starts_with("ok "));
    fs::write(root.join("allow-exit"), []).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while Path::new(exit_address.trim()).exists() {
        assert!(
            Instant::now() < deadline,
            "completed parent retained its channel"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(std::os::unix::net::UnixStream::connect(exit_address.trim()).is_err());
    assert_eq!(
        call(
            &app,
            "agent_revoke_orchestration",
            json!({"session":exited["session"]})
        )
        .unwrap(),
        false
    );
    for row in agents.sessions.rows() {
        if let Some(id) = row.attached {
            let _ = sessions.close(id);
        }
    }
}

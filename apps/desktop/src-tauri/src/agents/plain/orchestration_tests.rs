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
    let result = tauminus_cli::worker_command(&["worker".into(), "start".into(), "codex".into()]);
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
    let helper = directory.path().join("benign-helper");
    let test_bin = posix_literal(std::env::current_exe().unwrap().to_str().unwrap());
    fs::write(&helper, format!(r#"#!/bin/sh
if [ -z "$TAUMINUS_PARENT_SOCKET" ]; then
  pwd -P >> workers
else
  printf '%s\n' "$TAUMINUS_PARENT_SOCKET" > endpoint
  while [ ! -f try-replacement ]; do sleep 0.02; done
  TAUMINUS_WORKER_TEST_REPORT=replacement {test_bin} --exact agents::plain::orchestration_tests::parent_cli
  while [ ! -f allow-first ]; do sleep 0.02; done
  TAUMINUS_WORKER_TEST_REPORT=first {test_bin} --exact agents::plain::orchestration_tests::parent_cli
  while [ ! -f allow-second ]; do sleep 0.02; done
  TAUMINUS_WORKER_TEST_REPORT=second {test_bin} --exact agents::plain::orchestration_tests::parent_cli
fi
read -r finish
"#)).unwrap();
    fs::set_permissions(&helper, fs::Permissions::from_mode(0o700)).unwrap();
    let builder = tauri::test::mock_builder()
        .channel_interceptor(|_, _, _, _| true)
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
    fs::write(moved.join("try-replacement"), []).unwrap();
    assert!(observed(&moved.join("replacement")).starts_with("refused "));
    assert!(!root.join("workers").exists() && !moved.join("workers").exists());
    fs::remove_dir(&root).unwrap();
    fs::rename(&moved, &root).unwrap();
    fs::write(root.join("allow-first"), []).unwrap();
    assert_eq!(observed(&root.join("first")), "ok\n");
    assert_eq!(
        observed(&root.join("workers")).trim(),
        root.to_str().unwrap()
    );
    assert_eq!(
        call(
            &app,
            "agent_revoke_orchestration",
            json!({"session":opened["session"]})
        )
        .unwrap(),
        true
    );
    assert_eq!(
        call(
            &app,
            "agent_revoke_orchestration",
            json!({"session":opened["session"]})
        )
        .unwrap(),
        false
    );
    fs::write(root.join("allow-second"), []).unwrap();
    assert!(observed(&root.join("second")).starts_with("refused "));
    assert_eq!(
        fs::read_to_string(root.join("workers"))
            .unwrap()
            .lines()
            .count(),
        1
    );
    let sessions = app.state::<Arc<tauminus_app::SessionManager>>();
    for row in app.state::<super::AgentsState>().sessions.rows() {
        if let Some(id) = row.attached {
            let _ = sessions.close(id);
        }
    }
}

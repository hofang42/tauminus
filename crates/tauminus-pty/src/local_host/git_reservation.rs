// SPDX-FileCopyrightText: 2026 Tauminus contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use std::path::PathBuf;
use std::sync::Arc;

use super::{BoxFuture, ExecError, ExecOutput, ExecRequest, GitSnapshotDir, Semaphore, local_run};

struct ReservationParent(PathBuf);
impl Drop for ReservationParent {
    fn drop(&mut self) {
        // Preserve unexpected data if this directory ceased to be empty.
        let _ = std::fs::remove_dir(&self.0);
    }
}

/// Git registers the destination in a private, empty worktree for the lifetime of
/// the ref transaction. Ordinary checkout and worktree-add commands see it as occupied.
pub(super) fn merge(
    slots: Arc<Semaphore>,
    request: ExecRequest,
    checkout: String,
    destination: String,
) -> BoxFuture<'static, Result<ExecOutput, ExecError>> {
    Box::pin(async move {
        let parent = ReservationParent(
            GitSnapshotDir::create_private_path(&std::env::temp_dir(), "tm-branch")
                .map_err(|error| ExecError::Spawn(error.to_string()))?,
        );
        let path = parent.0.join("reservation");
        let path_arg = path
            .to_str()
            .ok_or_else(|| ExecError::Spawn("Invalid temporary path".into()))?
            .to_owned();
        let (_alive, gone) = tokio::sync::watch::channel(false);
        // Finish releasing this registration even when the caller closes its dialog.
        let owner = tokio::spawn(async move {
            let run = async |args: Vec<String>| {
                let mut command = request.clone();
                let end = command
                    .argv
                    .iter()
                    .position(|arg| arg == "-C")
                    .ok_or_else(|| ExecError::Spawn("Missing Git checkout".into()))?
                    + 2;
                if command.argv.get(end - 1) != Some(&checkout) {
                    return Err(ExecError::ScopeChanged("Checkout changed.".into()));
                }
                command.argv.truncate(end);
                command.argv.extend(args);
                command.stdin = None;
                command.atomic_stdin = false;
                local_run(&slots, command, None, None).await
            };
            let registered = run(vec![
                "worktree".into(),
                "add".into(),
                "--no-checkout".into(),
                "--no-guess-remote".into(),
                "--".into(),
                path_arg.clone(),
                destination,
            ])
            .await?;
            if registered.code != Some(0) {
                return Ok(registered);
            }
            let result = if registered.post_pin_error.is_some() {
                Err(ExecError::ScopeChanged(
                    "Checkout changed during branch reservation.".into(),
                ))
            } else {
                local_run(&slots, request.clone(), Some(gone), None).await
            };
            // No working files or index are populated by --no-checkout. Retire only
            // the Git link that we created and let Git remove its own metadata.
            if std::fs::symlink_metadata(&path).is_ok_and(|meta| meta.is_dir()) {
                std::fs::remove_file(path.join(".git"))
                    .map_err(|e| ExecError::Unresolved(e.to_string()))?;
                std::fs::remove_dir(&path).map_err(|e| ExecError::Unresolved(e.to_string()))?;
            }
            let released = run(vec![
                "worktree".into(),
                "remove".into(),
                "--".into(),
                path_arg,
            ])
            .await?;
            if released.code != Some(0) || released.post_pin_error.is_some() {
                return Err(ExecError::Unresolved(
                    "Refresh the branch and Git worktree registrations.".into(),
                ));
            }
            drop(parent);
            result
        });
        owner
            .await
            .map_err(|e| ExecError::Unresolved(e.to_string()))?
    })
}

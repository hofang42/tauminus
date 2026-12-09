// SPDX-FileCopyrightText: 2026 Tauminus contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! One Linux Unix socket per explicitly enabled foreground PTY. The descriptor's
//! kernel peer is checked against the PTY, including immediately before admission.

use std::os::fd::AsRawFd;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use tauminus_agents::{LaunchRequest, Launcher};
use tauminus_app::agents::orchestration::RunGrant;
use tauminus_app::agents::{AgentSessions, StartRequest};
use tauminus_app::ports::{HelperLocator, LocalRunPeer, OutputSink, ScreenModel, SinkClosed};
use tauminus_app::preflight::Preflight;
use tauminus_app::{LocalShells, Projects, SessionManager};
use tauminus_domain::agent_launch::{AgentCli, AgentMode};
use tauminus_domain::{HostRef, OsFamily, SessionMeta, TerminalSize};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{UnixListener, UnixStream};

use super::{CommandError, PreflightInventory, Start, launch_error, start_of};

pub(super) struct Receiver {
    listener: UnixListener,
    root: Arc<RunDirectory>,
    _directory: tempfile::TempDir,
}

/// Pin the launch directory through chdir. portable-pty closes unrelated descriptors before
/// executing the program, after std::process::Command has changed into its cwd.
struct RunDirectory {
    file: std::fs::File,
    path: PathBuf,
}

impl RunDirectory {
    fn open(path: &Path) -> Result<Self, CommandError> {
        let file = std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(nix::libc::O_DIRECTORY | nix::libc::O_NOFOLLOW)
            .open(path)
            .map_err(launch_error)?;
        Ok(Self {
            file,
            path: path.to_owned(),
        })
    }

    fn cwd(&self) -> Result<PathBuf, CommandError> {
        let now = std::fs::symlink_metadata(&self.path).map_err(launch_error)?;
        let pinned = self.file.metadata().map_err(launch_error)?;
        if !now.is_dir() || now.dev() != pinned.dev() || now.ino() != pinned.ino() {
            return Err(launch_error(
                "The project's original folder has been replaced.",
            ));
        }
        Ok(PathBuf::from(format!(
            "/proc/self/fd/{}",
            self.file.as_raw_fd()
        )))
    }
}

impl Receiver {
    pub(super) fn prepare(mut launch: Start) -> Result<(Start, Self), CommandError> {
        if !tauminus_pty::local_run_peer_supported() {
            return Err(launch_error(
                "This Linux kernel cannot authenticate a foreground worker process.",
            ));
        }
        let Start::Local(shell, _) = &mut launch else {
            return Err(launch_error("A local PTY is required."));
        };
        let root =
            Arc::new(RunDirectory::open(shell.cwd.as_deref().ok_or_else(
                || launch_error("Choose the saved project folder."),
            )?)?);
        shell.cwd = Some(root.cwd()?);
        let directory = tempfile::Builder::new()
            .prefix("tauminus-run-")
            .permissions(std::fs::Permissions::from_mode(0o700))
            .tempdir()
            .map_err(launch_error)?;
        // Make the run command available in this PTY even when the desktop was launched
        // from an application menu and its installation folder is absent from PATH.
        let bin = directory.path().join("bin");
        std::fs::create_dir(&bin).map_err(launch_error)?;
        std::os::unix::fs::symlink(
            std::env::current_exe().map_err(launch_error)?,
            bin.join("tauminus"),
        )
        .map_err(launch_error)?;
        let inherited = std::env::var_os("PATH").unwrap_or_default();
        let paths =
            std::env::join_paths(std::iter::once(bin).chain(std::env::split_paths(&inherited)))
                .map_err(launch_error)?;
        let paths = paths
            .into_string()
            .map_err(|_| launch_error("The launch PATH is not UTF-8."))?;
        shell.env.push(("PATH".into(), paths));
        let path = directory.path().join("parent.sock");
        let listener = UnixListener::bind(&path).map_err(launch_error)?;
        let path = path
            .to_str()
            .ok_or_else(|| launch_error("Temporary socket path is not UTF-8."))?;
        shell
            .env
            .push(("TAUMINUS_PARENT_SOCKET".to_owned(), path.to_owned()));
        Ok((
            launch,
            Self {
                listener,
                root,
                _directory: directory,
            },
        ))
    }

    pub(super) async fn serve(
        self,
        peer: Arc<dyn LocalRunPeer>,
        grant: RunGrant,
        worker: WorkerLauncher,
    ) {
        let mut ended = grant.ended();
        loop {
            let accepted = tokio::select! {
                biased;
                _ = ended.wait_for(|done| *done) => break,
                result = self.listener.accept() => result,
            };
            let Ok((socket, _)) = accepted else { break };
            let Ok(std_socket) = socket.into_std() else {
                continue;
            };
            if !peer.owns(&std_socket) {
                continue;
            }
            let Ok(proof) = std_socket.try_clone() else {
                continue;
            };
            let Ok(mut socket) = UnixStream::from_std(std_socket) else {
                continue;
            };
            let mut input = Vec::new();
            let read = tokio::time::timeout(
                Duration::from_secs(2),
                (&mut socket).take(65).read_to_end(&mut input),
            )
            .await;
            if !matches!(read, Ok(Ok(_))) || input.len() > 64 || !peer.owns(&proof) {
                continue;
            }
            let reply = if input == b"status\n" {
                grant
                    .scope()
                    .map(|s| format!("ok {}\n", s.project.as_str()))
                    .map_err(launch_error)
            } else if let Some(cli) = std::str::from_utf8(&input)
                .ok()
                .and_then(|s| s.strip_prefix("start "))
                .and_then(|s| s.strip_suffix('\n'))
                .and_then(AgentCli::from_id)
                .filter(|cli| *cli != AgentCli::Custom)
            {
                worker
                    .start(
                        &grant,
                        cli,
                        Arc::clone(&peer),
                        proof,
                        Arc::clone(&self.root),
                    )
                    .await
                    .map(|()| "ok\n".to_owned())
            } else {
                Err(launch_error("Unknown worker request."))
            };
            let line = reply
                .unwrap_or_else(|e| format!("error {}\n", e.message.replace(['\r', '\n'], " ")));
            let _ = tokio::time::timeout(Duration::from_secs(2), socket.write_all(line.as_bytes()))
                .await;
        }
    }
}

pub(super) struct WorkerLauncher {
    pub(super) projects: Arc<Projects>,
    pub(super) shells: LocalShells,
    pub(super) sessions: Arc<SessionManager>,
    pub(super) agents: Arc<AgentSessions>,
    pub(super) screens: Arc<dyn ScreenModel>,
    pub(super) inventory: Arc<Preflight>,
    pub(super) helper: Arc<dyn HelperLocator>,
    pub(super) size: TerminalSize,
}

// The session manager retains the worker's recent screen and feeds the native agent tap.
struct WorkerOutput;
impl OutputSink for WorkerOutput {
    fn send_output(&self, _: Vec<u8>) -> Result<(), SinkClosed> {
        Ok(())
    }
    fn send_exit(&self, _: Option<u32>) {}
}

impl WorkerLauncher {
    async fn start(
        &self,
        parent: &RunGrant,
        cli: AgentCli,
        peer: Arc<dyn LocalRunPeer>,
        proof: std::os::unix::net::UnixStream,
        root: Arc<RunDirectory>,
    ) -> Result<(), CommandError> {
        let scope = parent.scope().map_err(launch_error)?;
        let token = tauminus_agents::runtime::plain_launch_token().map_err(launch_error)?;
        let reservation = parent
            .reserve_worker(&token, AgentMode::Supervised)
            .map_err(launch_error)?;
        let (key, attach) = self.agents.reserve_plain(&scope.host, &token)?;
        let conversation =
            tauminus_agents::runtime::plain_conversation(cli, &[]).map_err(launch_error)?;
        let plan = Launcher::new(Arc::new(PreflightInventory(Arc::clone(&self.inventory))))
            .with_helper(Arc::clone(&self.helper))
            .plan(
                &scope.host,
                "This computer",
                &LaunchRequest {
                    cli,
                    mode: AgentMode::Supervised,
                    args: vec![],
                    agent: token.clone(),
                    session: None,
                    hook: None,
                    family: OsFamily::Posix,
                    executable: None,
                    conversation: conversation.new_id(),
                },
            )
            .await
            .map_err(launch_error)?;
        if scope.host != HostRef::Local || plan.mode != Some(AgentMode::Supervised) {
            return Err(launch_error(
                "A worker must have a verified supervised launch mode.",
            ));
        }
        let Start::Local(mut shell, _) = start_of(plan, &scope.host, OsFamily::Posix, None)? else {
            return Err(launch_error("This worker requires a local PTY."));
        };
        shell
            .env
            .push(("TAUMINUS_PARENT_SOCKET".into(), String::new()));
        let session_slot = self.sessions.reserve()?;
        let saved = reservation
            .hold_project(&self.projects)
            .await
            .map_err(launch_error)?;
        let local = self.shells.clone();
        let size = self.size;
        let expected_folder = scope.folder.clone();
        let (stream, receipt) = tauri::async_runtime::spawn_blocking(move || {
            if !peer.owns(&proof) {
                return Err(launch_error("The calling process left its parent run."));
            }
            if root.path.to_str() != Some(expected_folder.as_str()) {
                return Err(launch_error("The parent project folder changed."));
            }
            let cwd = root.cwd()?;
            let receipt = reservation
                .dispatch(&saved, |_, _| {
                    shell.cwd = Some(cwd);
                    true
                })
                .map_err(launch_error)?
                .ok_or_else(|| launch_error("The worker could not be admitted."))?;
            match local.launch_agent(&shell, size) {
                Ok(stream) => Ok((stream, receipt)),
                Err(error) => {
                    // Only an OS refusal before spawn releases the permit immediately. A failure
                    // preparing the PTY after spawn has an unknown process outcome.
                    if matches!(
                        &error,
                        tauminus_app::SessionError::Launch(
                            tauminus_app::ports::LaunchError::Spawn { .. }
                                | tauminus_app::ports::LaunchError::FolderUnavailable { .. }
                        )
                    ) {
                        receipt.failed_before_start();
                    }
                    Err(CommandError::from(error))
                }
            }
        })
        .await
        .map_err(launch_error)??;
        let (sink, handle) = self.agents.sink(WorkerOutput);
        let mut meta = SessionMeta::local();
        meta.agent = true;
        let session = self.sessions.attach(session_slot, stream, sink, meta);
        let enrolled = (|| {
            handle.set(session).expect("new worker stream handle");
            receipt
                .bind_stream(session, &handle)
                .map_err(launch_error)?;
            let request = StartRequest {
                host: scope.host,
                project: Some(scope.project),
                folder: Some(scope.folder),
                mode: AgentMode::Supervised,
                cli,
                args: vec![],
                executable: None,
            };
            self.agents.record_plain(
                request,
                key.clone(),
                token,
                conversation.reference(),
                Some(AgentMode::Supervised),
            )?;
            self.agents.stream_started_replaying(
                attach,
                session,
                &handle,
                &*self.screens,
                size,
                None,
            )?;
            Ok::<(), CommandError>(())
        })();
        if enrolled.is_err() {
            let _ = self.sessions.close(session);
        }
        enrolled
    }
}

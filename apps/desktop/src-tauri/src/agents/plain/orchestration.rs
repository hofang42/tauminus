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
use tauminus_app::agents::orchestration::{ReservationAuthority, RunGrant, RunProject, WorkerScope};
use tauminus_app::agents::{AgentSessions, StartRequest};
use tauminus_app::ports::{HelperLocator, LocalRunPeer, OutputSink, ScreenModel, SinkClosed};
use tauminus_app::preflight::Preflight;
use tauminus_app::{LocalShells, Projects, SessionManager, TaskRunAuthority, TaskWorktree};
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
        let grant = Arc::new(grant);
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
                (&mut socket).take(4201).read_to_end(&mut input),
            )
            .await;
            if !matches!(read, Ok(Ok(_))) || input.len() > 4200 || !peer.owns(&proof) {
                continue;
            }
            let reply = if input == b"status\n" {
                grant
                    .scope()
                    .map(|s| format!("ok {}\n", s.project.as_str()))
                    .map_err(launch_error)
            } else {
                match parse_request(&input) {
                    Some(Request::FanOut(count, prompt)) => {
                        let mut branches = Vec::new();
                        let mut failure = None;
                        for _ in 0..count {
                            let socket = match proof.try_clone() {
                                Ok(socket) => socket,
                                Err(e) => {
                                    failure = Some(launch_error(e));
                                    break;
                                }
                            };
                            match worker
                                .handle(
                                    &grant,
                                    Request::Start(AgentCli::Codex, None, Some(prompt)),
                                    Arc::clone(&peer),
                                    socket,
                                    Arc::clone(&self.root),
                                )
                                .await
                            {
                                Ok(reply) => {
                                    branches.push(reply.trim().trim_start_matches("ok ").to_owned())
                                }
                                Err(e) => {
                                    failure = Some(e);
                                    break;
                                }
                            }
                        }
                        match failure {
                            Some(e) if !branches.is_empty() => Err(launch_error(format!(
                                "Started {}. {}",
                                branches.join(", "),
                                e.message
                            ))),
                            Some(e) => Err(e),
                            None => Ok(format!("ok {}\n", branches.join(" "))),
                        }
                    }
                    Some(request) => {
                        worker
                            .handle(
                                &grant,
                                request,
                                Arc::clone(&peer),
                                proof,
                                Arc::clone(&self.root),
                            )
                            .await
                    }
                    None => Err(launch_error("Unknown worker or task request.")),
                }
            };
            let line = reply
                .unwrap_or_else(|e| format!("error {}\n", e.message.replace(['\r', '\n'], " ")));
            let _ = tokio::time::timeout(Duration::from_secs(2), socket.write_all(line.as_bytes()))
                .await;
        }
    }
}

enum Request<'a> {
    Start(AgentCli, Option<&'a str>, Option<&'a str>),
    FanOut(u8, &'a str),
    Create(&'a str),
}

fn parse_request(input: &[u8]) -> Option<Request<'_>> {
    let text = std::str::from_utf8(input).ok()?.strip_suffix('\n')?;
    if let Some((count, prompt)) = text
        .strip_prefix("fan-out ")
        .and_then(|s| s.split_once('\n'))
    {
        let count = count.parse::<u8>().ok()?;
        return ((2..=4).contains(&count)
            && !prompt.trim().is_empty()
            && prompt.len() <= 4096
            && !prompt.chars().any(|c| c.is_control()))
        .then_some(Request::FanOut(count, prompt));
    }
    let mut parts = text.split(' ');
    let verb = parts.next()?;
    let first = parts.next()?;
    let arg = parts.next();
    if parts.next().is_some() {
        return None;
    }
    let name_valid = |s: &str| {
        !s.is_empty()
            && s.len() <= 64
            && s.as_bytes()[0].is_ascii_alphanumeric()
            && s.bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
    };
    match verb {
        "create" if arg.is_none() && name_valid(first) => Some(Request::Create(first)),
        "start" if arg.is_none_or(name_valid) => AgentCli::from_id(first)
            .filter(|cli| *cli != AgentCli::Custom)
            .map(|cli| Request::Start(cli, arg, None)),
        _ => None,
    }
}

enum Authority {
    Parent(Arc<RunGrant>),
    Worker(ReservationAuthority),
}

struct Caller {
    peer: Arc<dyn LocalRunPeer>,
    socket: std::os::unix::net::UnixStream,
    authority: Authority,
    root: Arc<RunDirectory>,
}

impl TaskRunAuthority for Caller {
    fn check(&self) -> Result<(), tauminus_app::ports::ExecError> {
        let authorized = match &self.authority {
            Authority::Parent(parent) => parent.scope().is_ok(),
            Authority::Worker(reservation) => reservation.authorized(),
        };
        if !authorized || !self.peer.owns(&self.socket) || self.root.cwd().is_err() {
            return Err(tauminus_app::ports::ExecError::ScopeChanged(
                "The calling run or saved project changed.".into(),
            ));
        }
        Ok(())
    }
}

pub(super) struct WorkerLauncher {
    pub(super) projects: Arc<Projects>,
    pub(super) approved_setup: (String, Vec<Vec<String>>),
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
    async fn handle(
        &self,
        parent: &Arc<RunGrant>,
        request: Request<'_>,
        peer: Arc<dyn LocalRunPeer>,
        proof: std::os::unix::net::UnixStream,
        root: Arc<RunDirectory>,
    ) -> Result<String, CommandError> {
        let scope = parent.scope().map_err(launch_error)?;
        let caller = |authority| Arc::new(Caller {
            peer,
            socket: proof,
            authority,
            root,
        });
        let (cli, name, prompt) = match request {
            Request::Create(name) => {
                let authority = caller(Authority::Parent(Arc::clone(parent)));
                let tree = self.create_task(&scope, name, authority).await?;
                return Ok(format!("ok {}\n", tree.branch));
            }
            Request::Start(cli, name, prompt) => (cli, name, prompt),
            Request::FanOut(_, _) => {
                return Err(launch_error(
                    "A fan-out must dispatch each worker individually.",
                ));
            }
        };
        let token = tauminus_agents::runtime::plain_launch_token().map_err(launch_error)?;
        let reservation = parent
            .reserve_worker(&token, AgentMode::Supervised)
            .map_err(launch_error)?;
        let authority = caller(Authority::Worker(reservation.authority()));
        authority.check().map_err(launch_error)?;
        let (key, attach) = self.agents.reserve_plain(&scope.host, &token)?;
        let args = prompt.map_or_else(Vec::new, |prompt| vec!["--".to_owned(), prompt.to_owned()]);
        let conversation =
            tauminus_agents::runtime::plain_conversation(cli, &args).map_err(launch_error)?;
        let plan = Launcher::new(Arc::new(PreflightInventory(Arc::clone(&self.inventory))))
            .with_helper(Arc::clone(&self.helper))
            .plan(
                &scope.host,
                "This computer",
                &LaunchRequest {
                    cli,
                    mode: AgentMode::Supervised,
                    args: args.clone(),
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
        let generated = format!("worker-{}", token.as_str());
        let tree = self
            .create_task(&scope, name.unwrap_or(&generated), Arc::clone(&authority))
            .await?;
        let reply = format!("ok {}\n", tree.branch);
        let identity = tree
            .identity
            .as_deref()
            .ok_or_else(|| launch_error("The new checkout could not be verified."))?;
        let checkout = self
            .projects
            .task_checkout(
                &scope.project,
                &scope.folder,
                &tree.branch,
                tree.path.as_str(),
                identity,
            )
            .await
            .map_err(launch_error)?;
        let identity = checkout
            .directory_identity()
            .ok_or_else(|| launch_error("The new checkout directory could not be verified."))?;
        let directory = RunDirectory::open(Path::new(tree.path.as_str()))?;
        let physical = directory.file.metadata().map_err(launch_error)?;
        if physical.dev() != identity.device || physical.ino() != identity.inode {
            return Err(launch_error("The selected worker checkout was replaced."));
        }
        checkout.confirm_identity().await.map_err(launch_error)?;
        let registration = checkout.registration_pins().to_vec();
        let saved = RunProject::hold_checkout(checkout, &scope.project, &scope.host, &scope.folder)
            .map_err(launch_error)?;
        let local = self.shells.clone();
        let size = self.size;
        let (stream, receipt) = tauri::async_runtime::spawn_blocking(move || {
            let mut launched = Err(launch_error("The calling run or selected checkout changed."));
            let receipt = reservation
                .dispatch(&saved, |_, _| {
                    if !authority.peer.owns(&authority.socket) || authority.root.cwd().is_err() {
                        return false;
                    }
                    if let Err(error) = tauminus_pty::verify_local_checkout_pins(&registration) {
                        launched = Err(launch_error(error));
                        return false;
                    }
                    let Ok(cwd) = directory.cwd() else {
                        return false;
                    };
                    shell.cwd = Some(cwd);
                    match local.launch_agent(&shell, size) {
                        Ok(stream) => launched = Ok(stream),
                        Err(error) => {
                            // After an ambiguous native failure the process may still be running.
                            let definitely_refused = matches!(
                                &error,
                                tauminus_app::SessionError::Launch(
                                    tauminus_app::ports::LaunchError::Spawn { .. }
                                        | tauminus_app::ports::LaunchError::FolderUnavailable { .. }
                                )
                            );
                            launched = Err(CommandError::from(error));
                            return !definitely_refused;
                        }
                    }
                    true
                })
                .map_err(launch_error)?;
            Ok::<_, CommandError>((
                launched?,
                receipt.ok_or_else(|| launch_error("The worker could not be admitted."))?,
            ))
        })
        .await
        .map_err(launch_error)??;
        let reaped = stream
            .terminator
            .reaped()
            .ok_or_else(|| launch_error("The worker process has no native exit witness."))?;
        let (sink, handle) = self.agents.sink(WorkerOutput);
        let mut meta = SessionMeta::local();
        meta.agent = true;
        let session = self.sessions.attach(session_slot, stream, sink, meta);
        let enrolled = (|| {
            handle.set(session).expect("new worker stream handle");
            receipt
                .bind_process(session, &handle, reaped)
                .map_err(launch_error)?;
            let request = StartRequest {
                host: scope.host,
                project: Some(scope.project),
                folder: Some(tree.path.to_string()),
                mode: AgentMode::Supervised,
                cli,
                args,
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
        enrolled.map(|()| reply)
    }

    async fn create_task(
        &self,
        scope: &WorkerScope,
        name: &str,
        authority: Arc<Caller>,
    ) -> Result<TaskWorktree, CommandError> {
        authority.check().map_err(launch_error)?;
        let (tree, setup) = self
            .projects
            .create_for_run(&scope.project, &scope.folder, name, &self.approved_setup, authority)
            .await
            .map_err(launch_error)?;
        setup.map_err(|why| launch_error(format!("{} was created but setup failed: {why}", tree.branch)))?;
        Ok(tree)
    }
}

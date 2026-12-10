// SPDX-FileCopyrightText: 2026 Tauminus contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Process-local authorization for a foreground parent run. A renderer-visible session
//! key or launch tag is not a credential. Only the opt-in start returns a grant.

use std::collections::HashMap;
use std::num::NonZeroUsize;
use std::sync::{Arc, Mutex, PoisonError, Weak};

use super::{AgentError, AgentSessions, Book, Record, StartRequest};
use crate::Projects;
use crate::ports::StoreLock;
use tauminus_domain::agent_launch::{AgentMode, LaunchToken};
use tauminus_domain::{AgentRef, HostRef, ProjectId, RuntimeKind, SessionId, SessionKey};

/// Location and maximum requested launch mode inherited from the consenting parent.
#[derive(Debug, PartialEq, Eq)]
pub struct WorkerScope {
    pub host: HostRef,
    pub project: ProjectId,
    pub folder: String,
    pub mode: AgentMode,
}

#[derive(Debug, thiserror::Error)]
pub enum GrantError {
    #[error("The parent run is unavailable or its orchestration grant has ended.")]
    Parent,
    #[error("A supervised parent cannot authorize a full-access worker.")]
    Mode,
    #[error("The project's worker limit has been reached.")]
    Limit,
    #[error("The worker launch is already reserved or registered.")]
    Duplicate,
    #[error("The saved project location has changed or could not be verified.")]
    Project,
    #[error(transparent)]
    Start(#[from] AgentError),
}

#[derive(Debug)]
pub(super) struct Parent {
    ended: tokio::sync::watch::Sender<bool>,
    key: SessionKey,
    launch: LaunchToken,
    stream: SessionId,
    project: ProjectId,
    folder: String,
    mode: AgentMode,
}

impl Parent {
    pub(super) fn end(&self) {
        self.ended.send_replace(true);
    }

    fn matches(&self, record: &Record) -> bool {
        record.agent.as_ref() == Some(&self.launch)
            && record.project.as_ref() == Some(&self.project)
            && record.folder.as_ref() == Some(&self.folder)
            && record.launch_mode == Some(self.mode)
            && !record.state.has_exited()
            && !record.guarded_full_access
            && !record.state.is_stale()
    }
}

#[derive(Debug)]
struct Slot {
    reservation: Arc<()>,
    parent: Arc<Parent>,
    /// Once an enqueue succeeds, only native confirmation of exit or failed launch frees it.
    admitted: bool,
    stream: Option<SessionId>,
    native_exit: bool,
}

#[derive(Debug, Default)]
pub(super) struct Registry {
    slots: HashMap<SessionKey, Slot>,
    workers: HashMap<SessionId, SessionKey>,
    limits: HashMap<ProjectId, NonZeroUsize>,
}

impl Book {
    pub(super) fn check_parent_registration(&self, key: &SessionKey, record: &Record) -> Result<(), AgentError> {
        if record.orchestration.is_some()
            && (self.records.contains_key(key)
                || record
                    .agent
                    .as_ref()
                    .is_some_and(|token| self.by_agent.contains_key(token))
                || self.orchestration.is_worker(key)
                || self.lost.contains(&key.host))
        {
            return Err(AgentError::Duplicate);
        }
        Ok(())
    }
}

impl Registry {
    pub(super) fn is_worker(&self, key: &SessionKey) -> bool {
        self.slots.contains_key(key)
    }

    pub(super) fn revoke(&mut self, parent: &Arc<Parent>) {
        parent.end();
        self.slots
            .retain(|_, slot| slot.admitted || !Arc::ptr_eq(&slot.parent, parent));
    }

    pub(super) fn worker_exited(&mut self, stream: SessionId, native_exit: bool) {
        if let Some(key) = self.workers.get(&stream)
            && self
                .slots
                .get(key)
                .is_some_and(|slot| slot.stream == Some(stream) && slot.native_exit == native_exit)
        {
            self.slots.remove(key);
            self.workers.remove(&stream);
        }
    }

    pub(super) fn link_lost(&mut self, host: &HostRef) {
        self.slots
            .retain(|_, slot| slot.admitted || slot.parent.key.host != *host);
    }

    pub(super) fn host_guarded(&mut self, host: &HostRef) {
        self.slots.retain(|_, slot| {
            slot.admitted
                || slot.parent.key.host != *host
                || slot.parent.mode != AgentMode::FullAccess
        });
    }
}

/// Native run capability. It is never serialized, reconstructed from a row, or inherited by a worker.
#[derive(Debug)]
pub struct RunGrant {
    changes: tokio::sync::broadcast::Sender<super::AgentChange>,
    book: Weak<Mutex<Book>>,
    parent: Arc<Parent>,
}

fn active(book: &Book, parent: &Arc<Parent>) -> bool {
    !book.lost.contains(&parent.key.host)
        && book.records.get(&parent.key).is_some_and(|r| {
            r.orchestration
                .as_ref()
                .is_some_and(|g| Arc::ptr_eq(g, parent))
                && parent.matches(r)
                && r.attached == Some(parent.stream)
        })
}

/// The authoritative saved project, with its file writers excluded through admission.
pub struct RunProject {
    project: ProjectId,
    host: HostRef,
    folder: String,
    _writers: StoreLock,
}

impl std::fmt::Debug for RunProject {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RunProject")
            .field("project", &self.project)
            .finish_non_exhaustive()
    }
}

impl RunProject {
    #[cfg(test)]
    pub(super) fn fixture(project: ProjectId, host: HostRef, folder: &str) -> Self {
        Self {
            project,
            host,
            folder: folder.to_owned(),
            _writers: Box::new(()),
        }
    }

    /// Acquire a current project location. The native caller keeps this guard through launch.
    pub async fn hold(
        projects: &Projects,
        project: &ProjectId,
        host: &HostRef,
        folder: &str,
    ) -> Result<Self, GrantError> {
        if project.is_home() {
            return Err(GrantError::Project);
        }
        let (writers, saved) = projects
            .hold_run_project(project)
            .await
            .map_err(|_| GrantError::Project)?;
        Self::from_saved(project, host, folder, writers, saved)
    }

    /// Reuse selected-agent admission to hold the saved project and the worktree's
    /// symbolic HEAD until the worker process starts.
    pub async fn worker_checkout(
        projects: &Projects,
        scope: &WorkerScope,
        tree: &crate::TaskWorktree,
    ) -> Result<(Self, crate::ports::TaskAgentPin), GrantError> {
        let identity = tree.identity.as_deref().ok_or(GrantError::Project)?;
        let (writers, pin) = projects.task_agent_target(
            &scope.project, &scope.host, &scope.folder, &tree.branch, tree.path.as_str(), identity,
        ).await.map_err(|_| GrantError::Project)?;
        Ok((Self { project: scope.project.clone(), host: scope.host.clone(), folder: scope.folder.clone(), _writers: writers }, pin))
    }

    fn from_saved(
        project: &ProjectId,
        host: &HostRef,
        folder: &str,
        writers: StoreLock,
        saved: Option<tauminus_domain::Project>,
    ) -> Result<Self, GrantError> {
        let saved = saved
            .filter(|p| &p.id == project && &p.host == host && p.path.as_str() == folder)
            .ok_or(GrantError::Project)?;
        Ok(Self {
            project: saved.id,
            host: saved.host,
            folder: saved.path.as_str().to_owned(),
            _writers: writers,
        })
    }
}

/// Facts supplied by the foreground launcher after opening this PTY.
#[derive(Debug)]
pub struct ParentOpened {
    pub request: StartRequest,
    pub key: SessionKey,
    pub launch: LaunchToken,
    pub conversation: Option<AgentRef>,
    pub mode: AgentMode,
    pub stream: SessionId,
}

impl AgentSessions {
    /// Record an explicitly opted-in, freshly opened PTY. An existing row can never mint a new grant.
    pub fn record_parent_run(
        &self,
        opened: ParentOpened,
        saved: &RunProject,
    ) -> Result<RunGrant, GrantError> {
        let ParentOpened {
            request,
            key,
            launch,
            conversation,
            mode,
            stream,
        } = opened;
        if key.host != saved.host
            || key.host != request.host
            || key.instance.kind() != RuntimeKind::Plain
            || key.runtime_id.as_str() != "pty"
            || key.instance != tauminus_domain::RuntimeInstance::plain_agent(&launch)
            || request.project.as_ref() != Some(&saved.project)
            || request.folder.as_deref() != Some(saved.folder.as_str())
        {
            return Err(GrantError::Parent);
        }
        let parent = Arc::new(Parent {
            ended: tokio::sync::watch::Sender::new(false),
            key: key.clone(),
            launch: launch.clone(),
            stream,
            project: saved.project.clone(),
            folder: saved.folder.clone(),
            mode,
        });
        self.record_plain_scoped(
            request,
            key,
            launch,
            conversation,
            Some(mode),
            Some(Arc::clone(&parent)),
        )?;
        Ok(RunGrant {
            changes: self.changes.clone(),
            book: Arc::downgrade(&self.book),
            parent,
        })
    }

    /// Close the grant for this exact native foreground stream. Stream IDs are never reused;
    /// a stale UI action cannot revoke a newer run in the same tab.
    pub fn revoke_foreground_orchestration(&self, stream: SessionId) -> bool {
        let mut book = self.book();
        let Some(key) = book.current_stream_key(stream) else {
            return false;
        };
        let Some(parent) = book
            .records
            .get_mut(&key)
            .and_then(|r| r.orchestration.take())
        else {
            return false;
        };
        book.orchestration.revoke(&parent);
        self.publish(&mut book, &key);
        true
    }

    /// Device-local project limit. Reducing it leaves current workers charged until they exit.
    pub fn set_project_worker_limit(&self, project: ProjectId, limit: NonZeroUsize) {
        self.book().orchestration.limits.insert(project, limit);
    }
}

impl RunGrant {
    /// Wake an authenticated native receiver when its run ends or is revoked.
    pub fn ended(&self) -> tokio::sync::watch::Receiver<bool> {
        self.parent.ended.subscribe()
    }

    /// Scope for preparing a native operation. Admission still checks the current parent and project.
    pub fn scope(&self) -> Result<WorkerScope, GrantError> {
        let book = self.book.upgrade().ok_or(GrantError::Parent)?;
        let book = book.lock().unwrap_or_else(PoisonError::into_inner);
        if !active(&book, &self.parent) {
            return Err(GrantError::Parent);
        }
        Ok(WorkerScope {
            host: self.parent.key.host.clone(),
            project: self.parent.project.clone(),
            folder: self.parent.folder.clone(),
            mode: self.parent.mode,
        })
    }

    /// Withdraw outstanding authorizations. A running worker still counts against the project.
    pub fn revoke(&self) {
        if let Some(book) = self.book.upgrade() {
            let mut book = book.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(record) = book.records.get_mut(&self.parent.key)
                && record
                    .orchestration
                    .as_ref()
                    .is_some_and(|g| Arc::ptr_eq(g, &self.parent))
            {
                record.orchestration = None;
                book.orchestration.revoke(&self.parent);
                book.publish_row(&self.parent.key, &self.changes);
            }
        }
    }

    /// Reserve one permit for a native-generated worker launch tag. The caller supplies neither host nor project.
    pub fn reserve_worker(
        &self,
        launch: &LaunchToken,
        mode: AgentMode,
    ) -> Result<WorkerReservation, GrantError> {
        let book = self.book.upgrade().ok_or(GrantError::Parent)?;
        let mut book = book.lock().unwrap_or_else(PoisonError::into_inner);
        if !active(&book, &self.parent) {
            return Err(GrantError::Parent);
        }
        if mode == AgentMode::FullAccess && self.parent.mode != mode {
            return Err(GrantError::Mode);
        }
        let child = SessionKey::new(
            self.parent.key.host.clone(),
            tauminus_domain::RuntimeInstance::plain_agent(launch),
            self.parent.key.runtime_id.clone(),
        );
        if book.by_agent.contains_key(launch)
            || book.records.contains_key(&child)
            || book.orchestration.slots.contains_key(&child)
        {
            return Err(GrantError::Duplicate);
        }
        let registry = &mut book.orchestration;
        let limit = registry
            .limits
            .get(&self.parent.project)
            .map_or(4, |limit| limit.get());
        if registry
            .slots
            .values()
            .filter(|s| s.parent.project == self.parent.project)
            .count()
            >= limit
        {
            return Err(GrantError::Limit);
        }
        let reservation = Arc::new(());
        registry.slots.insert(
            child.clone(),
            Slot {
                reservation: Arc::clone(&reservation),
                parent: Arc::clone(&self.parent),
                admitted: false,
                stream: None,
                native_exit: false,
            },
        );
        Ok(WorkerReservation {
            reservation,
            book: self.book.clone(),
            parent: Arc::clone(&self.parent),
            child,
            mode,
        })
    }
}

impl Drop for RunGrant {
    fn drop(&mut self) {
        self.revoke();
    }
}

/// A waiting worker releases its slot when the requester cancels or drops it.
#[derive(Debug)]
pub struct WorkerReservation {
    reservation: Arc<()>,
    book: Weak<Mutex<Book>>,
    parent: Arc<Parent>,
    child: SessionKey,
    mode: AgentMode,
}

impl WorkerReservation {
    /// A read-only, non-serializable proof for this queued operation. The child cannot
    /// use this proof to mint a grant or reserve more workers.
    pub fn authority(&self) -> ReservationAuthority {
        ReservationAuthority {
            book: self.book.clone(),
            parent: Arc::clone(&self.parent),
            child: self.child.clone(),
            reservation: Arc::clone(&self.reservation),
        }
    }

    /// Pin the current saved scope immediately before the receiver's launch. A caller carrying
    /// a queued request must not reuse a location acquired before that wait.
    pub async fn hold_project(&self, projects: &Projects) -> Result<RunProject, GrantError> {
        RunProject::hold(
            projects,
            &self.parent.project,
            &self.parent.key.host,
            &self.parent.folder,
        )
        .await
    }

    /// Admit at the receiver while the saved project is pinned. The synchronous receiver must
    /// not reenter `AgentSessions`. Return false only for a definite refusal.
    pub fn dispatch(
        self,
        saved: &RunProject,
        admit: impl FnOnce(&SessionKey, &WorkerScope) -> bool,
    ) -> Result<Option<AdmittedWorker>, GrantError> {
        if saved.host != self.parent.key.host
            || saved.project != self.parent.project
            || saved.folder != self.parent.folder
        {
            return Err(GrantError::Project);
        }
        let book = self.book.upgrade().ok_or(GrantError::Parent)?;
        let mut book = book.lock().unwrap_or_else(PoisonError::into_inner);
        if !active(&book, &self.parent) {
            return Err(GrantError::Parent);
        }
        let slot = book
            .orchestration
            .slots
            .get_mut(&self.child)
            .filter(|s| !s.admitted && Arc::ptr_eq(&s.reservation, &self.reservation))
            .ok_or(GrantError::Parent)?;
        // A panic or ambiguous handoff is charged until the native launcher proves otherwise.
        slot.admitted = true;
        let accepted = admit(
            &self.child,
            &WorkerScope {
                host: self.parent.key.host.clone(),
                project: self.parent.project.clone(),
                folder: self.parent.folder.clone(),
                mode: self.mode,
            },
        );
        slot.admitted = accepted;
        Ok(accepted.then(|| AdmittedWorker {
            reservation: Arc::clone(&self.reservation),
            book: self.book.clone(),
            child: self.child.clone(),
        }))
    }
}

#[derive(Debug)]
pub struct ReservationAuthority {
    book: Weak<Mutex<Book>>,
    parent: Arc<Parent>,
    child: SessionKey,
    reservation: Arc<()>,
}

impl ReservationAuthority {
    pub fn authorized(&self) -> bool {
        let Some(book) = self.book.upgrade() else {
            return false;
        };
        let book = book.lock().unwrap_or_else(PoisonError::into_inner);
        active(&book, &self.parent)
            && book
                .orchestration
                .slots
                .get(&self.child)
                .is_some_and(|slot| {
                    !slot.admitted && Arc::ptr_eq(&slot.reservation, &self.reservation)
                })
    }
}

/// Admission might already have started a process. Dropping the receipt keeps it charged.
#[derive(Debug)]
pub struct AdmittedWorker {
    reservation: Arc<()>,
    book: Weak<Mutex<Book>>,
    child: SessionKey,
}

impl AdmittedWorker {
    /// Bind the native worker stream before enrolling its output/exit sink. An old receipt or
    /// an exit from another stream cannot free the replacement worker's slot.
    pub fn bind_stream(
        &self,
        stream: SessionId,
        handle: &super::StreamHandle,
    ) -> Result<(), GrantError> {
        self.bind(stream, handle, false)
    }

    /// Only the native waiter's positive reap acknowledgement releases this slot. A closed
    /// widget or a lost output stream does not establish that the process exited.
    pub fn bind_process(
        &self,
        stream: SessionId,
        handle: &super::StreamHandle,
        mut reaped: tokio::sync::watch::Receiver<bool>,
    ) -> Result<(), GrantError> {
        self.bind(stream, handle, true)?;
        let book = self.book.clone();
        tokio::spawn(async move {
            if reaped.wait_for(|done| *done).await.is_ok()
                && let Some(book) = book.upgrade()
            {
                book.lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .orchestration
                    .worker_exited(stream, true);
            }
        });
        Ok(())
    }

    fn bind(
        &self,
        stream: SessionId,
        handle: &super::StreamHandle,
        native_exit: bool,
    ) -> Result<(), GrantError> {
        let book = self.book.upgrade().ok_or(GrantError::Parent)?;
        let mut book = book.lock().unwrap_or_else(PoisonError::into_inner);
        if book.orchestration.workers.contains_key(&stream) {
            return Err(GrantError::Duplicate);
        }
        let slot = book
            .orchestration
            .slots
            .get_mut(&self.child)
            .filter(|s| {
                s.admitted && s.stream.is_none() && Arc::ptr_eq(&s.reservation, &self.reservation)
            })
            .ok_or(GrantError::Parent)?;
        slot.stream = Some(stream);
        slot.native_exit = native_exit;
        book.orchestration
            .workers
            .insert(stream, self.child.clone());
        if handle.has_ended() && !handle.was_lost() {
            book.orchestration.worker_exited(stream, false);
        }
        Ok(())
    }

    /// The native launcher established that the process never started. A registered worker
    /// remains charged until its actual exit, even if a stale caller reports failure.
    pub fn failed_before_start(self) {
        if let Some(book) = self.book.upgrade() {
            let mut book = book.lock().unwrap_or_else(PoisonError::into_inner);
            if !book.records.contains_key(&self.child)
                && book
                    .orchestration
                    .slots
                    .get(&self.child)
                    .is_some_and(|slot| {
                        slot.admitted
                            && slot.stream.is_none()
                            && Arc::ptr_eq(&slot.reservation, &self.reservation)
                    })
            {
                book.orchestration.slots.remove(&self.child);
            }
        }
    }
}

impl Drop for WorkerReservation {
    fn drop(&mut self) {
        if let Some(book) = self.book.upgrade() {
            let mut book = book.lock().unwrap_or_else(PoisonError::into_inner);
            if book
                .orchestration
                .slots
                .get(&self.child)
                .is_some_and(|s| !s.admitted && Arc::ptr_eq(&s.reservation, &self.reservation))
            {
                book.orchestration.slots.remove(&self.child);
            }
        }
    }
}

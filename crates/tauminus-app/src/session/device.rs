// SPDX-FileCopyrightText: 2026 Tauminus contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use std::{fmt::Debug, sync::Arc};

use tauminus_domain::{SessionId, TerminalSize};
use tokio::sync::broadcast;

use super::{RECENT_OUTPUT, SessionError, SessionLease, SessionManager, lock};

/// Rights of an authenticated transport connection to one host session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceAccess {
    Watch,
    MayTakeControl,
}

/// Supplied by the host transport. The connection number is host-assigned.
/// The implementation checks the authenticated and paired connection and
/// its rights to this session. Unknown and revoked connections return None.
pub trait DeviceAuthorizer: Debug + Send + Sync {
    fn access(&self, connection: u64, session: SessionId) -> Option<DeviceAccess>;
}

#[derive(Debug, thiserror::Error)]
pub enum DeviceSessionError {
    #[error("device session access is not authorized")]
    NotAuthorized,
    #[error(transparent)]
    Session(#[from] SessionError),
    #[error(transparent)]
    Output(#[from] broadcast::error::RecvError),
}

/// Live handle kept on the host for one authorized connection to one session.
/// Opening or dropping a view does not take control, change focus in another
/// view, resize the stream or start a process.
#[derive(Debug)]
pub struct DeviceSession {
    sessions: Arc<SessionManager>,
    id: SessionId,
    connection: u64,
    grant: Option<SessionLease>,
    output: broadcast::Receiver<Arc<[u8]>>,
}

/// Host identity retained by an admitted device delivery while it waits for a writer.
#[derive(Debug, Clone)]
pub(crate) struct DeviceAuthority {
    authorizer: std::sync::Weak<dyn DeviceAuthorizer>,
    connection: u64,
    session: SessionId,
}

impl DeviceAuthority {
    pub(crate) fn may_control(&self) -> bool {
        self.authorizer
            .upgrade()
            .and_then(|a| a.access(self.connection, self.session))
            == Some(DeviceAccess::MayTakeControl)
    }
}

impl SessionManager {
    /// Install the host's connection authorizer once. Until installed the
    /// manager denies all device attachments.
    pub fn set_device_authorizer(
        &self,
        authorizer: Arc<dyn DeviceAuthorizer>,
    ) -> Result<(), Arc<dyn DeviceAuthorizer>> {
        self.device_authorizer.set(authorizer)
    }

    fn device_access(
        &self,
        connection: u64,
        id: SessionId,
    ) -> Result<DeviceAccess, DeviceSessionError> {
        self.device_authorizer
            .get()
            .and_then(|authorizer| authorizer.access(connection, id))
            .ok_or(DeviceSessionError::NotAuthorized)
    }

    /// Attach after the host's transport has authenticated the peer and authorized
    /// this session. Only trusted host code owns a manager; do not expose this
    /// method as a renderer or network command accepting a client-supplied id.
    /// Returns recent terminal bytes followed by a gap-free live subscription.
    pub fn attach_authorized_device(
        self: &Arc<Self>,
        connection: u64,
        id: SessionId,
    ) -> Result<(Vec<u8>, DeviceSession), DeviceSessionError> {
        let (tail, output) = self.subscribe_device_output(connection, id)?;
        Ok((
            tail,
            DeviceSession {
                sessions: Arc::clone(self),
                id,
                connection,
                grant: None,
                output,
            },
        ))
    }
    /// Reattaches the trusted local desktop to the same live process after its
    /// sink has reported a gap. Start a fresh view from this bounded byte tail
    /// and then read the ordered receiver. This does not grant input control.
    pub fn reattach_local_output(
        &self,
        id: SessionId,
    ) -> Result<(Vec<u8>, broadcast::Receiver<Arc<[u8]>>), SessionError> {
        self.subscribe_output(id)
    }

    fn subscribe_device_output(
        &self,
        connection: u64,
        id: SessionId,
    ) -> Result<(Vec<u8>, broadcast::Receiver<Arc<[u8]>>), DeviceSessionError> {
        self.device_access(connection, id)?;
        let subscription = self.subscribe_output(id)?;
        // The connection may close or lose its grant while the history is locked.
        self.device_access(connection, id)?;
        Ok(subscription)
    }

    fn subscribe_output(
        &self,
        id: SessionId,
    ) -> Result<(Vec<u8>, broadcast::Receiver<Arc<[u8]>>), SessionError> {
        let control = self.control(id)?;
        let recent = lock(&control.recent);
        let output = control
            .device_output
            .get_or_init(|| broadcast::channel(64).0)
            .subscribe();
        // An original desktop may already be waiting for an acknowledgement.
        control.acked.notify_one();
        Ok((recent.last(RECENT_OUTPUT), output))
    }
}

impl DeviceSession {
    /// Restarts this view's output at the bounded terminal tail after a gap.
    /// The replacement subscription starts at the end of the returned tail.
    /// Keep the same authenticated handle so recovery neither gives a watcher
    /// control nor discards the current holder's grant.
    pub fn recover_output(&mut self) -> Result<Vec<u8>, DeviceSessionError> {
        let (tail, output) = self
            .sessions
            .subscribe_device_output(self.connection, self.id)?;
        self.output = output;
        Ok(tail)
    }

    /// Each call observes this device's next chunk. On lag, call
    /// [`Self::recover_output`] for a fresh tail. Closing the runtime ends the subscription.
    /// The transport must cancel pending reads on disconnect or revocation.
    /// Dropping the read future consumes no frame.
    pub async fn next_output(&mut self) -> Result<Arc<[u8]>, DeviceSessionError> {
        self.sessions.device_access(self.connection, self.id)?;
        let frame = self.output.recv().await?;
        self.sessions.device_access(self.connection, self.id)?;
        Ok(frame)
    }

    fn may_control(&self) -> Result<(), DeviceSessionError> {
        match self.sessions.device_access(self.connection, self.id)? {
            DeviceAccess::MayTakeControl => Ok(()),
            DeviceAccess::Watch => Err(DeviceSessionError::NotAuthorized),
        }
    }

    /// Handle the explicit Take control action from this authorized connection.
    pub fn take_control(&mut self) -> Result<(), DeviceSessionError> {
        self.may_control()?;
        let authorizer = self
            .sessions
            .device_authorizer
            .get()
            .ok_or(DeviceSessionError::NotAuthorized)?;
        let authority = DeviceAuthority {
            authorizer: Arc::downgrade(authorizer),
            connection: self.connection,
            session: self.id,
        };
        self.grant = Some(self.sessions.grant_control(self.id, Some(authority))?);
        Ok(())
    }

    pub async fn write(&self, data: Vec<u8>) -> Result<(), DeviceSessionError> {
        self.may_control()?;
        Ok(self
            .sessions
            .write_from_peer(self.id, self.grant.as_ref(), data)
            .await?)
    }

    pub async fn resize(&self, size: TerminalSize) -> Result<(), DeviceSessionError> {
        self.may_control()?;
        Ok(self
            .sessions
            .resize_from_peer(self.id, self.grant.as_ref(), size)
            .await?)
    }
}

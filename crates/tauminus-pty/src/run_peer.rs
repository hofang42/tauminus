// SPDX-FileCopyrightText: 2026 Tauminus contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Linux associates a connected Unix socket with the connecting process. A worker-command
//! caller must belong to the session portable-pty created for the still-live parent.

use std::mem::size_of_val;
use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::sync::Arc;

use nix::poll::{PollFd, PollFlags, PollTimeout, poll};
use nix::sys::socket::{getsockopt, sockopt::PeerCredentials};
use nix::sys::wait::{Id, WaitPidFlag, WaitStatus, waitid};
use nix::unistd::{Pid, getsid};
use tauminus_app::ports::LocalRunPeer;

use crate::process::ProcessGuard;

pub(super) struct PtyRunPeer {
    leader: i32,
    process: Arc<ProcessGuard>,
}

impl PtyRunPeer {
    pub(super) fn new(leader: i32, process: Arc<ProcessGuard>) -> Self {
        Self { leader, process }
    }
}

// Linux 6.5 introduced SO_PEERPIDFD. Opening a pidfd for the numeric SO_PEERCRED pid
// instead could pin an unrelated replacement that received the same pid.
#[allow(
    unsafe_code,
    reason = "nix 0.28 has no SO_PEERPIDFD wrapper; Linux returns one owned descriptor"
)]
fn peer_descriptor(socket: &UnixStream) -> Option<OwnedFd> {
    let mut fd: nix::libc::c_int = -1;
    let mut size = nix::libc::socklen_t::try_from(size_of_val(&fd)).ok()?;
    // SAFETY: socket is borrowed for this call. Both out-pointers address live writable
    // values and the supplied size is exactly the size of the descriptor.
    let result = unsafe {
        nix::libc::getsockopt(
            socket.as_raw_fd(),
            nix::libc::SOL_SOCKET,
            nix::libc::SO_PEERPIDFD,
            (&raw mut fd).cast(),
            &raw mut size,
        )
    };
    if result != 0 || fd < 0 {
        return None;
    }
    // SAFETY: the successful call gave us sole ownership of this new descriptor.
    let owned = unsafe { OwnedFd::from_raw_fd(fd) };
    (usize::try_from(size).ok()? == size_of_val(&fd)).then_some(owned)
}

/// A kernel or sandbox that cannot attest a Unix peer cannot issue a useful run grant.
pub fn supported() -> bool {
    UnixStream::pair()
        .ok()
        .is_some_and(|(a, _)| peer_descriptor(&a).is_some())
}

fn live(fd: &OwnedFd) -> bool {
    let mut fds = [PollFd::new(fd.as_fd(), PollFlags::POLLIN)];
    matches!(poll(&mut fds, PollTimeout::ZERO), Ok(0))
}

// WNOWAIT observes an exited but not yet reaped parent without consuming the waiter's event.
fn parent_running(leader: Pid) -> bool {
    let flags = WaitPidFlag::WEXITED | WaitPidFlag::WNOWAIT | WaitPidFlag::WNOHANG;
    matches!(waitid(Id::Pid(leader), flags), Ok(WaitStatus::StillAlive))
}

impl LocalRunPeer for PtyRunPeer {
    fn owns(&self, socket: &UnixStream) -> bool {
        let Ok(peer) = getsockopt(socket, PeerCredentials) else {
            return false;
        };
        let Some(fd) = peer_descriptor(socket) else {
            return false;
        };
        let mut owned = false;
        self.process.while_alive(|| {
            let leader = Pid::from_raw(self.leader);
            // The guard excludes reaping/reuse of the session leader during this check.
            // The pidfd ties the numeric SID lookup to the original connecting process.
            owned = parent_running(leader)
                && live(&fd)
                && getsid(Some(leader)) == Ok(leader)
                && getsid(Some(Pid::from_raw(peer.pid()))) == Ok(leader)
                && live(&fd)
                && parent_running(leader);
        });
        owned
    }
}

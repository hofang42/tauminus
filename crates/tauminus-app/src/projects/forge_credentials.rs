// SPDX-FileCopyrightText: 2026 Tauminus contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Vault credentials are used only by the native HTTPS receiver.

use std::sync::Arc;
use crate::ports::{BoxFuture, Secret};
use crate::vault::{TokenProvider, Vault};
use super::{Projects, TaskWorktreeError};

/// The three bounded, read-only forge calls used by the worktree UI.
pub enum ForgeRead<'a> {
    GitHubIssues { repository: &'a str, page: u32 },
    GitHubReview { query: &'static str, owner: &'a str, name: &'a str, number: u32 },
    LinearIssues { query: &'static str, project: &'a str, after: Option<&'a str> },
}

/// The adapter chooses the provider endpoint. No URL or authorization header comes from the renderer.
pub trait ForgeTransport: Send + Sync {
    fn read<'a>(&'a self, request: ForgeRead<'a>, token: Secret) -> BoxFuture<'a, Result<Vec<u8>, TaskWorktreeError>>;
}

pub(super) struct ForgeCredentials {
    pub(super) vault: Arc<Vault>,
    pub(super) transport: Arc<dyn ForgeTransport>,
}

impl Projects {
    pub(super) async fn authenticated_forge_read(&self, request: ForgeRead<'_>) -> Result<Option<Vec<u8>>, TaskWorktreeError> {
        let Some(credentials) = &self.forge_credentials else { return Ok(None); };
        let provider = match &request {
            ForgeRead::GitHubIssues { .. } | ForgeRead::GitHubReview { .. } => TokenProvider::GitHub,
            ForgeRead::LinearIssues { .. } => TokenProvider::Linear,
        };
        // Existing CLI authentication works independently of the device vault.
        // A locked vault must never expose a stored provider credential.
        if !credentials.vault.is_open().await { return Ok(None); }
        let token = match credentials.vault.provider_token(provider).await {
            Ok(value) => value,
            Err(crate::vault::VaultError::Locked) => return Ok(None),
            Err(error) => return Err(TaskWorktreeError::ForgeVault(error)),
        };
        match token {
            Some(token) => credentials.transport.read(request, token).await.map(Some),
            None => Ok(None),
        }
    }
}

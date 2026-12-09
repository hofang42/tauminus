// SPDX-FileCopyrightText: 2026 Tauminus contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Authenticated issue and feedback reads. Credentials never enter a process argument or environment.

use std::time::Duration;
use reqwest::{Client, header, redirect};
use tauminus_app::ports::{BoxFuture, Secret};
use tauminus_app::{ForgeRead, ForgeTransport, TaskWorktreeError};

pub struct TokenRequests {
    client: Option<Client>,
}

impl Default for TokenRequests {
    fn default() -> Self {
        let client = super::github::tls().ok().and_then(|tls| Client::builder()
            .tls_backend_preconfigured(tls).https_only(true).no_proxy().referer(false)
            .redirect(redirect::Policy::none()).user_agent("Tauminus")
            .connect_timeout(Duration::from_secs(10)).timeout(Duration::from_secs(25))
            .build().ok());
        Self { client }
    }
}

impl ForgeTransport for TokenRequests {
    fn read<'a>(&'a self, request: ForgeRead<'a>, token: Secret) -> BoxFuture<'a, Result<Vec<u8>, TaskWorktreeError>> {
        Box::pin(async move {
            let error = || match &request {
                ForgeRead::GitHubIssues { .. } => TaskWorktreeError::IssueList,
                ForgeRead::GitHubReview { .. } => TaskWorktreeError::ReviewRead,
                ForgeRead::LinearIssues { .. } => TaskWorktreeError::LinearIssues,
            };
            let client = self.client.as_ref().ok_or_else(error)?;
            let (builder, cap) = match &request {
                ForgeRead::GitHubIssues { repository, page } => (
                    client.get(format!("https://api.github.com/repos/{repository}/issues?state=open&per_page=50&page={page}"))
                        .bearer_auth(token.as_str()), 256 * 1024),
                ForgeRead::GitHubReview { query, owner, name, number } => (
                    client.post("https://api.github.com/graphql").bearer_auth(token.as_str())
                        .json(&serde_json::json!({"query":query,"variables":{"owner":owner,"name":name,"number":number}})), 512 * 1024),
                ForgeRead::LinearIssues { query, project, after } => {
                    let mut authorization = header::HeaderValue::from_str(token.as_str()).map_err(|_| error())?;
                    authorization.set_sensitive(true);
                    (client.post("https://api.linear.app/graphql").header(header::AUTHORIZATION, authorization)
                        .json(&serde_json::json!({"query":query,"variables":{"id":project,"after":after}})), 256 * 1024)
                }
            };
            let mut response = builder.send().await.map_err(|_| error())?;
            if !response.status().is_success() || response.content_length().is_some_and(|n| n > cap as u64) {return Err(error());}
            let mut bytes = Vec::new();
            while let Some(chunk) = response.chunk().await.map_err(|_| error())? {
                if chunk.len() > cap - bytes.len() {return Err(error());}
                bytes.extend_from_slice(&chunk);
            }
            Ok(bytes)
        })
    }
}

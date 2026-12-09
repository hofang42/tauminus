// SPDX-FileCopyrightText: 2026 Tauminus contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Authenticated requests for project issues and review feedback.

use std::time::Duration;

use reqwest::{Client, ClientBuilder, Request, header, redirect};
use tauminus_app::ports::{BoxFuture, Secret};
use tauminus_app::{ForgeRead, ForgeTransport, TaskWorktreeError};

/// Native client for the GitHub and Linear API endpoints.
pub struct TokenRequests {
    client: Option<Client>,
}

fn client(builder: ClientBuilder) -> reqwest::Result<Client> {
    builder
        .no_proxy()
        .referer(false)
        .redirect(redirect::Policy::none())
        .user_agent("Tauminus")
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(25))
        .build()
}

impl Default for TokenRequests {
    fn default() -> Self {
        let client = super::github::tls().ok().and_then(|tls| {
            client(Client::builder().tls_backend_preconfigured(tls).https_only(true)).ok()
        });
        Self { client }
    }
}

fn read_error(read: &ForgeRead<'_>) -> TaskWorktreeError {
    match read {
        ForgeRead::GitHubIssues { .. } => TaskWorktreeError::IssueList,
        ForgeRead::GitHubReview { .. } => TaskWorktreeError::ReviewRead,
        ForgeRead::LinearIssues { .. } => TaskWorktreeError::LinearIssues,
    }
}

fn request(client: &Client, read: &ForgeRead<'_>, token: &Secret) -> Result<(Request, usize), TaskWorktreeError> {
    let (builder, limit) = match read {
        ForgeRead::GitHubIssues { repository, page } => (
            client.get(format!("https://api.github.com/repos/{repository}/issues?state=open&per_page=50&page={page}"))
                .bearer_auth(token.as_str()),
            256 * 1024,
        ),
        ForgeRead::GitHubReview { query, owner, name, number } => (
            client.post("https://api.github.com/graphql")
                .bearer_auth(token.as_str())
                .json(&serde_json::json!({"query":query,"variables":{"owner":owner,"name":name,"number":number}})),
            512 * 1024,
        ),
        ForgeRead::LinearIssues { query, project, after } => {
            let mut value = header::HeaderValue::from_str(token.as_str()).map_err(|_| read_error(read))?;
            value.set_sensitive(true);
            (client.post("https://api.linear.app/graphql")
                .header(header::AUTHORIZATION, value)
                .json(&serde_json::json!({"query":query,"variables":{"id":project,"after":after}})), 256 * 1024)
        }
    };
    Ok((builder.build().map_err(|_| read_error(read))?, limit))
}

async fn fetch(client: &Client, request: Request, limit: usize, read: &ForgeRead<'_>) -> Result<Vec<u8>, TaskWorktreeError> {
    let mut response = client.execute(request).await.map_err(|_| read_error(read))?;
    if !response.status().is_success() || response.content_length().is_some_and(|n| n > limit as u64) {
        return Err(read_error(read));
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| read_error(read))? {
        if chunk.len() > limit - bytes.len() {
            return Err(read_error(read));
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

impl ForgeTransport for TokenRequests {
    fn read<'a>(&'a self, read: ForgeRead<'a>, token: Secret) -> BoxFuture<'a, Result<Vec<u8>, TaskWorktreeError>> {
        Box::pin(async move {
            let client = self.client.as_ref().ok_or_else(|| read_error(&read))?;
            let (request, limit) = request(client, &read, &token)?;
            fetch(client, request, limit, &read).await
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
    use tokio::net::TcpListener;

    #[test]
    fn provider_token_requests_use_the_fixed_api_and_keep_credentials_in_sensitive_headers() {
        let transport = TokenRequests::default();
        let client = transport.client.as_ref().unwrap();
        let token = Secret::new("fixture-token".to_owned());
        let reads = [
            (ForgeRead::GitHubIssues {repository:"octo/notes",page:2}, "https://api.github.com/repos/octo/notes/issues?state=open&per_page=50&page=2", "Bearer fixture-token"),
            (ForgeRead::GitHubReview {query:"query{}",owner:"octo",name:"notes",number:3}, "https://api.github.com/graphql", "Bearer fixture-token"),
            (ForgeRead::LinearIssues {query:"query{}",project:"project",after:None}, "https://api.linear.app/graphql", "fixture-token"),
        ];
        for (read, url, authorization) in reads {
            let (request, _) = request(client, &read, &token).unwrap();
            assert_eq!(request.url().as_str(), url);
            let value = &request.headers()[header::AUTHORIZATION];
            assert_eq!(value, authorization);
            assert!(value.is_sensitive());
            if let Some(body) = request.body() {
                let text = std::str::from_utf8(body.as_bytes().unwrap()).unwrap();
                assert!(!text.contains(token.as_str()));
            }
        }
    }

    #[tokio::test]
    async fn provider_token_request_refuses_redirect_and_only_the_first_receiver_gets_the_header() {
        let origin = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let origin_port = origin.local_addr().unwrap().port();
        let next = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let target = next.local_addr().unwrap();
        let first = tokio::spawn(async move {
            let (mut peer, _) = origin.accept().await.unwrap();
            let mut received = Vec::new();
            let mut chunk = [0u8; 512];
            while !received.windows(4).any(|w| w == b"\r\n\r\n") {
                let n = peer.read(&mut chunk).await.unwrap();
                assert!(n > 0 && received.len() + n <= 8192);
                received.extend_from_slice(&chunk[..n]);
            }
            let redirect = format!("HTTP/1.1 307 Temporary Redirect\r\nLocation: http://{target}/other\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            peer.write_all(redirect.as_bytes()).await.unwrap();
            String::from_utf8(received).unwrap()
        });
        let client = client(Client::builder().tls_backend_preconfigured(super::super::github::tls().unwrap())).unwrap();
        let read = ForgeRead::GitHubIssues { repository: "octo/notes", page: 1 };
        let (mut request, limit) = request(&client, &read, &Secret::new("synthetic-only".to_owned())).unwrap();
        *request.url_mut() = format!("http://127.0.0.1:{origin_port}/issues").parse().unwrap();
        assert!(matches!(fetch(&client, request, limit, &read).await, Err(TaskWorktreeError::IssueList)));
        let headers = first.await.unwrap().to_ascii_lowercase();
        assert!(headers.contains("authorization: bearer synthetic-only\r\n"));
        assert!(tokio::time::timeout(Duration::from_millis(150), next.accept()).await.is_err());
    }
}

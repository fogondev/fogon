//! Multica adapter: implements the `Orchestrator` port against the Multica REST API.
//!
//! Driven adapter of the factory context (D5, D27). It is coded against
//! `.fogon/contracts/multica.yaml` and follows these rules:
//!
//! - The token is sent only to `/api/workspaces`, as a sensitive header, and is
//!   never printed, logged or put in an error (not even in `Debug`).
//! - `https` is required, `http` only for loopback hosts; redirects are not followed;
//!   certificate verification cannot be turned off.
//! - Response bodies are capped at 1 MiB while they are read and never copied into errors.

mod chat;
mod config;
mod gate;
mod line;
mod moves;
mod notes;
mod pulls;
mod refusals;
mod routing;
mod sync;
mod threads;
mod usage;
mod wakeups;

use std::collections::HashMap;
use std::fmt;
use std::path::Path;
use std::sync::{Mutex, Once};
use std::time::Duration;

use async_trait::async_trait;
use fogon_core::factory::application::{AgentSpec, LiveRuntime, Orchestrator, OrchestratorError};
use reqwest::header::{AUTHORIZATION, HeaderName, HeaderValue};
use reqwest::{Client, Response, StatusCode, redirect};
use serde::Deserialize;

pub use config::{ConfigError, UrlProblem};

const MAX_BODY_BYTES: usize = 1024 * 1024;
/// Cap for list responses (agents carry their full instructions).
const MAX_LIST_BYTES: usize = 8 * 1024 * 1024;
const MAX_VERSION_LEN: usize = 64;
const WORKSPACE_HEADER: HeaderName = HeaderName::from_static("x-workspace-slug");
/// The header a run's task token names its workspace with (by ID, as the agent CLI does).
const WORKSPACE_ID_HEADER: HeaderName = HeaderName::from_static("x-workspace-id");

/// Connect and whole-request timeouts of the adapter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timeouts {
    /// Time allowed to establish the connection.
    pub connect: Duration,
    /// Time allowed for a whole request, from connecting to the last byte.
    pub request: Duration,
}

impl Default for Timeouts {
    fn default() -> Self {
        Self {
            connect: Duration::from_secs(5),
            request: Duration::from_secs(10),
        }
    }
}

/// [`Orchestrator`] implementation over the Multica REST API.
pub struct MulticaOrchestrator {
    client: Client,
    base_url: String,
    authorization: HeaderValue,
    workspace: String,
    workspace_header: HeaderValue,
    /// `x-workspace-slug`, or `x-workspace-id` for a run's task token.
    workspace_header_name: HeaderName,
    timeouts: Timeouts,
    /// Requests go through a Unix socket.
    socket: bool,
    /// Agents as the latest snapshot saw them, so `update_agent` sends only what differs.
    agents: Mutex<HashMap<String, AgentSpec>>,
    /// The workspace `id`, read once for the issue list of a collection.
    workspace_id: Mutex<Option<String>>,
}

impl fmt::Debug for MulticaOrchestrator {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MulticaOrchestrator")
            .field("base_url", &self.base_url)
            .field("workspace", &self.workspace)
            .field("token", &"***")
            .finish_non_exhaustive()
    }
}

impl MulticaOrchestrator {
    /// The host the adapter talks to, with the port only when the URL has an explicit one
    /// (`multica.example.com` or `localhost:8080`). Nothing else of the URL: no scheme, path or
    /// user info.
    #[must_use]
    pub fn destination(&self) -> String {
        destination_of(&self.base_url)
    }
}

/// The base URL as the adapter uses it: checked like [`MulticaOrchestrator::new`] does, with no
/// trailing `/`. It identifies a Multica, for example as the account of a keychain entry.
///
/// # Errors
///
/// [`UrlProblem`] when the URL is not usable. It never contains the URL.
pub fn normalize_base_url(raw: &str) -> Result<String, UrlProblem> {
    config::parse_base_url(raw)
}

/// The host of a normalized base URL, with the port only when it is explicit (see
/// [`MulticaOrchestrator::destination`]). Empty when `base_url` does not parse.
#[must_use]
pub fn destination_of(base_url: &str) -> String {
    let Ok(url) = reqwest::Url::parse(base_url) else {
        return String::new();
    };
    let host = url.host_str().unwrap_or_default();
    match url.port() {
        Some(port) => format!("{host}:{port}"),
        None => host.to_owned(),
    }
}

#[derive(Deserialize)]
struct AppConfig {
    server_version: Option<String>,
}

#[derive(Deserialize)]
struct Workspace {
    slug: String,
}

/// Why a request produced no usable answer.
enum Failure {
    Orchestrator(OrchestratorError),
    /// The body passed the read cap; the text says so for the user.
    TooLarge(String),
}

impl Failure {
    /// The error a caller that does not handle each case sees.
    fn into_error(self) -> OrchestratorError {
        match self {
            Self::Orchestrator(error) => error,
            Self::TooLarge(reason) => OrchestratorError::UnexpectedResponse(reason),
        }
    }
}

impl MulticaOrchestrator {
    /// Builds the adapter with the default timeouts (5 s to connect, 10 s per request).
    ///
    /// `base_url` must be `https` (or `http` for `localhost`, `127.0.0.1` and `::1`), with no
    /// user info, query or fragment; one trailing `/` is removed and a path prefix is kept.
    /// Surrounding whitespace of the three values is ignored.
    ///
    /// # Errors
    ///
    /// [`ConfigError`] when a value is unusable. The error never contains the value.
    pub fn new(base_url: &str, token: &str, workspace: &str) -> Result<Self, ConfigError> {
        Self::with_timeouts(base_url, token, workspace, Timeouts::default())
    }

    /// Like [`MulticaOrchestrator::new`] with explicit timeouts (tests use short ones).
    ///
    /// # Errors
    ///
    /// [`ConfigError`] when a value is unusable. The error never contains the value.
    pub fn with_timeouts(
        base_url: &str,
        token: &str,
        workspace: &str,
        timeouts: Timeouts,
    ) -> Result<Self, ConfigError> {
        Self::build(
            base_url,
            token,
            workspace,
            WORKSPACE_HEADER,
            (timeouts, None),
        )
    }

    /// The adapter of one agent run: it authenticates with the run's task token (`mat_`) and
    /// names the workspace by ID, so it can read no more than the agent itself.
    ///
    /// # Errors
    ///
    /// [`ConfigError`] when a value is unusable. The error never contains the value.
    pub fn for_run(
        base_url: &str,
        token: &str,
        workspace_id: &str,
        timeouts: Timeouts,
    ) -> Result<Self, ConfigError> {
        Self::build(
            base_url,
            token,
            workspace_id,
            WORKSPACE_ID_HEADER,
            (timeouts, None),
        )
    }

    /// Like [`MulticaOrchestrator::new`], but every request goes through the Unix socket at
    /// `socket` instead of a TCP connection (the emulator of `fogon qa run` in a sandbox that
    /// cannot bind a port, FOGO-140). The URL still names the host (`http://localhost`).
    ///
    /// # Errors
    ///
    /// [`ConfigError::InvalidSocket`], and nothing is sent, unless the URL is plain `http` to a
    /// loopback host and `socket` is an absolute path. A real (`https`) Multica can never be
    /// redirected to a socket. The error never contains the URL or the path.
    #[cfg(unix)]
    pub fn over_socket(
        base_url: &str,
        token: &str,
        workspace: &str,
        socket: &Path,
    ) -> Result<Self, ConfigError> {
        Self::build(
            base_url,
            token,
            workspace,
            WORKSPACE_HEADER,
            (Timeouts::default(), Some(socket)),
        )
    }

    /// Whether requests go through a Unix socket (see [`MulticaOrchestrator::over_socket`]).
    #[must_use]
    pub fn over_unix_socket(&self) -> bool {
        self.socket
    }

    fn build(
        base_url: &str,
        token: &str,
        workspace: &str,
        workspace_header_name: HeaderName,
        (timeouts, socket): (Timeouts, Option<&Path>),
    ) -> Result<Self, ConfigError> {
        let base_url = config::parse_base_url(base_url).map_err(ConfigError::InvalidUrl)?;
        if socket.is_some_and(|path| !path.is_absolute() || !config::is_plain_http(&base_url)) {
            return Err(ConfigError::InvalidSocket);
        }
        let token = config::header_value(token).ok_or(ConfigError::InvalidToken)?;
        let workspace_header =
            config::header_value(workspace).ok_or(ConfigError::InvalidWorkspace)?;
        let workspace = workspace.trim().to_owned();

        let mut authorization = HeaderValue::from_bytes(
            [b"Bearer ".as_slice(), token.as_bytes()]
                .concat()
                .as_slice(),
        )
        .map_err(|_| ConfigError::InvalidToken)?;
        authorization.set_sensitive(true);

        install_crypto_provider();
        let mut builder = Client::builder()
            .redirect(redirect::Policy::none())
            .connect_timeout(timeouts.connect)
            .timeout(timeouts.request);
        if config::is_plain_http(&base_url) {
            // Loopback only: an environment proxy must never see the token in clear.
            builder = builder.no_proxy();
        }
        #[cfg(unix)]
        if let Some(path) = socket {
            builder = builder.unix_socket(path.to_path_buf());
        }
        #[cfg(not(unix))]
        if socket.is_some() {
            return Err(ConfigError::InvalidSocket);
        }
        let client = builder
            .build()
            .map_err(|_| ConfigError::InvalidUrl(UrlProblem::NotAnUrl))?;

        Ok(Self {
            client,
            base_url,
            authorization,
            workspace,
            workspace_header,
            workspace_header_name,
            timeouts,
            socket: socket.is_some(),
            agents: Mutex::new(HashMap::new()),
            workspace_id: Mutex::new(None),
        })
    }

    /// Sends `GET path` and returns the capped body of a `200` answer.
    async fn get(&self, path: &str, authenticated: bool) -> Result<Vec<u8>, Failure> {
        let mut request = self.client.get(format!("{}{path}", self.base_url));
        if authenticated {
            request = request
                .header(AUTHORIZATION, self.authorization.clone())
                .header(
                    self.workspace_header_name.clone(),
                    self.workspace_header.clone(),
                );
        }
        let response = request.send().await.map_err(|e| self.unreachable(&e))?;
        let status = response.status();
        if authenticated && matches!(status, StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN) {
            return Err(Failure::Orchestrator(OrchestratorError::Unauthorized));
        }
        if status != StatusCode::OK {
            return Err(unexpected(format!(
                "GET {path} returned HTTP {}",
                status.as_u16()
            )));
        }
        self.read_capped(response, &format!("GET {path}"), MAX_BODY_BYTES)
            .await
    }

    /// Reads the body chunk by chunk and stops as soon as it passes `cap` bytes.
    async fn read_capped(
        &self,
        mut response: Response,
        call: &str,
        cap: usize,
    ) -> Result<Vec<u8>, Failure> {
        let status = response.status().as_u16();
        let mib = cap / (1024 * 1024);
        let too_large = || {
            Failure::TooLarge(format!(
                "{call} returned HTTP {status} with a body over {mib} MiB"
            ))
        };
        if response
            .content_length()
            .is_some_and(|length| length > cap as u64)
        {
            return Err(too_large());
        }
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|e| self.unreachable(&e))? {
            if body.len() + chunk.len() > cap {
                return Err(too_large());
            }
            body.extend_from_slice(&chunk);
        }
        Ok(body)
    }

    /// Maps a transport error to a short human reason. Never formats the error itself,
    /// so nothing from the request (headers, token) can leak.
    fn unreachable(&self, error: &reqwest::Error) -> Failure {
        let reason = if error.is_timeout() {
            let limit = if error.is_connect() {
                self.timeouts.connect
            } else {
                self.timeouts.request
            };
            format!("timed out after {limit:?}")
        } else if refused(error) {
            "connection refused".to_owned()
        } else if error.is_connect() {
            connect_reason(error)
        } else {
            "the connection failed".to_owned()
        };
        Failure::Orchestrator(OrchestratorError::Unreachable(format!(
            "{reason} ({})",
            self.base_url
        )))
    }
}

#[async_trait]
impl Orchestrator for MulticaOrchestrator {
    async fn version(&self) -> Result<String, OrchestratorError> {
        self.version_inner().await.map_err(Failure::into_error)
    }

    async fn runtimes(&self) -> Result<Vec<LiveRuntime>, OrchestratorError> {
        self.live_runtimes().await
    }
}

impl MulticaOrchestrator {
    async fn version_inner(&self) -> Result<String, Failure> {
        let body = self.get("/api/workspaces", true).await?;
        let workspaces: Vec<Workspace> = parse(&body, "/api/workspaces")?;
        if !workspaces.iter().any(|w| w.slug == self.workspace) {
            return Err(Failure::Orchestrator(OrchestratorError::WorkspaceNotFound(
                self.workspace.clone(),
            )));
        }

        let body = self.get("/api/config", false).await?;
        let config: AppConfig = parse(&body, "/api/config")?;
        Ok(clean_version(config.server_version.as_deref()))
    }
}

fn parse<T: for<'de> Deserialize<'de>>(body: &[u8], path: &str) -> Result<T, Failure> {
    serde_json::from_slice(body).map_err(|_| {
        unexpected(format!(
            "GET {path} returned HTTP 200 with a body that is not the expected JSON"
        ))
    })
}

fn unexpected(reason: String) -> Failure {
    Failure::Orchestrator(OrchestratorError::UnexpectedResponse(reason))
}

/// Server version for display: one leading `v` removed; anything empty, long or with
/// characters outside `[0-9A-Za-z.+_-]` (untrusted data, may hold terminal escapes) is `unknown`.
fn clean_version(raw: Option<&str>) -> String {
    let version = raw.map_or_default(|v| v.strip_prefix('v').unwrap_or(v));
    let printable = version
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'+' | b'_' | b'-'));
    if version.is_empty() || version.len() > MAX_VERSION_LEN || !printable {
        "unknown".to_owned()
    } else {
        version.to_owned()
    }
}

fn source_chain(error: &reqwest::Error) -> Vec<&(dyn std::error::Error + 'static)> {
    let mut chain = Vec::new();
    let mut current = std::error::Error::source(error);
    while let Some(source) = current {
        chain.push(source);
        current = source.source();
    }
    chain
}

fn refused(error: &reqwest::Error) -> bool {
    source_chain(error).iter().any(|source| {
        source
            .downcast_ref::<std::io::Error>()
            .is_some_and(|io| io.kind() == std::io::ErrorKind::ConnectionRefused)
    })
}

fn connect_reason(error: &reqwest::Error) -> String {
    let details: Vec<String> = source_chain(error)
        .iter()
        .map(|source| source.to_string().to_lowercase())
        .collect();
    if details
        .iter()
        .any(|d| d.contains("certificate") || d.contains("tls") || d.contains("handshake"))
    {
        let last = details.last().cloned().unwrap_or_default();
        format!("TLS error: {last}")
    } else if details
        .iter()
        .any(|d| d.contains("dns") || d.contains("resolve"))
    {
        "could not resolve the host name".to_owned()
    } else {
        "could not connect".to_owned()
    }
}

fn install_crypto_provider() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        // Err only when another provider is already installed, which is fine.
        // `ring` is the provider approved in ADR 0002 (no `aws-lc-rs`); rustls 0.23.48 marks its
        // only constructor as deprecated (no post-quantum key exchange), which does not matter
        // for a version check against the user's own server.
        #[allow(deprecated)]
        let _ = rustls::crypto::ring::default_provider().install_default();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_version_keeps_plain_versions_only() {
        assert_eq!(clean_version(Some("v0.11.1")), "0.11.1");
        assert_eq!(clean_version(Some("vv1")), "v1");
        assert_eq!(
            clean_version(Some("1.2.3-rc.1+build_5")),
            "1.2.3-rc.1+build_5"
        );
        for bad in [None, Some(""), Some("v"), Some("a b"), Some("\u{1b}[2J")] {
            assert_eq!(clean_version(bad), "unknown");
        }
        assert_eq!(clean_version(Some(&"1".repeat(65))), "unknown");
        assert_eq!(clean_version(Some(&"1".repeat(64))), "1".repeat(64));
    }

    #[test]
    fn constructor_rejects_unusable_values_without_echoing_them() {
        let url = "https://multica.example.com";
        assert_eq!(
            MulticaOrchestrator::new("http://example.com", "t", "w").unwrap_err(),
            ConfigError::InvalidUrl(UrlProblem::InsecureScheme)
        );
        assert_eq!(
            MulticaOrchestrator::new(url, "tok\r\nen", "w").unwrap_err(),
            ConfigError::InvalidToken
        );
        assert_eq!(
            MulticaOrchestrator::new(url, "t", "w\nx").unwrap_err(),
            ConfigError::InvalidWorkspace
        );
        assert!(MulticaOrchestrator::new(url, " t \n", " w ").is_ok());
    }
}

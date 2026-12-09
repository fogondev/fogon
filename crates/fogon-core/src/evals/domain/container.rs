//! The eval container's values (FOGO-59 Part E): the image tag, the run's `docker run` description,
//! the token's shape and the barriers against an agent starting a real run.

use crate::shared::domain::Secret;

/// The repository name of the eval image: `fogon-eval:<tag>`.
pub const EVAL_IMAGE: &str = "fogon-eval";
/// The oldest Claude Code the eval image may carry: the version E3b-1 read from the built image.
pub const MIN_EVAL_CLI_VERSION: &str = "2.1.332";

/// A version of two to four numeric parts (`2.1.332`), as numbers; `None` for anything else.
fn version_parts(version: &str) -> Option<Vec<u64>> {
    let parts: Vec<u64> = version
        .split('.')
        .map(|part| {
            let digits = !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
            digits.then(|| part.parse().ok()).flatten()
        })
        .collect::<Option<_>>()?;
    (2..=4).contains(&parts.len()).then_some(parts)
}

/// Whether `id` is an engine content id: `sha256:` and 64 lowercase hex digits.
#[must_use]
pub fn is_content_id(id: &str) -> bool {
    id.strip_prefix("sha256:").is_some_and(|digits| {
        digits.len() == 64
            && digits
                .bytes()
                .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    })
}

/// Whether `version` is a plain numeric version, as the image's label must be.
#[must_use]
pub fn is_cli_version(version: &str) -> bool {
    version_parts(version).is_some()
}

/// Whether `version` is at least [`MIN_EVAL_CLI_VERSION`], compared as numbers (`2.1.40` is older
/// than `2.1.332`); an unreadable version is not.
#[must_use]
pub fn cli_version_is_enough(version: &str) -> bool {
    let (Some(have), Some(min)) = (version_parts(version), version_parts(MIN_EVAL_CLI_VERSION))
    else {
        return false;
    };
    let width = have.len().max(min.len());
    let pad = |mut parts: Vec<u64>| {
        parts.resize(width, 0);
        parts
    };
    pad(have) >= pad(min)
}

/// Where the run root is mounted inside the container: the only bind mount.
pub const EVAL_MOUNT: &str = "/eval";
/// The environment variable that carries the token, by name, into the container.
pub const TOKEN_ENV: &str = "CLAUDE_CODE_OAUTH_TOKEN";
/// The one prefix every Claude Code token starts with.
pub const TOKEN_PREFIX: &str = "sk-ant-oat";
/// Size of the container's `/tmp`.
pub const TMPFS: &str = "/tmp:rw,nosuid,nodev,size=512m";
/// Process limit of the container.
pub const PIDS_LIMIT: &str = "512";
/// Memory limit of the container.
pub const MEMORY: &str = "4g";
/// CPU limit of the container.
pub const CPUS: &str = "2";

/// The environment variables whose presence means an agent session started this command.
const AGENT_MARKERS: [&str; 8] = [
    "CLAUDECODE",
    "CLAUDE_CODE_ENTRYPOINT",
    "MULTICA_CLI_PATH",
    "MULTICA_TASK_ID",
    "MULTICA_AGENT_NAME",
    "MULTICA_AGENT_ID",
    "MULTICA_DAEMON_ID",
    "FOGON_AGENT_CLI_STATE",
];
/// The OS account the brigade's agents run as (D32).
const AGENT_ACCOUNT: &str = "fogon";

/// The image tag: 12 hex digits of a hash of every file of the build context, so a stale image is
/// detected. `files` is each admitted path with its working-tree content; order does not matter.
///
/// The hash (FNV-1a, 64 bits) only detects change; it is not a security measure.
#[must_use]
pub fn image_tag(files: &[(&str, &[u8])]) -> String {
    let mut sorted: Vec<_> = files.iter().collect();
    sorted.sort_by_key(|(path, _)| *path);
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut feed = |bytes: &[u8]| {
        for byte in bytes {
            hash = (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3);
        }
    };
    for (path, content) in sorted {
        feed(&(path.len() as u64).to_le_bytes());
        feed(path.as_bytes());
        feed(&(content.len() as u64).to_le_bytes());
        feed(content);
    }
    format!("{hash:016x}")[..12].to_owned()
}

/// Whether a Docker endpoint stays on this machine. A `tcp://` endpoint or a remote context would
/// take the token off it (N17).
#[must_use]
pub fn is_local_endpoint(endpoint: &str) -> bool {
    endpoint.starts_with("unix://") || endpoint.starts_with("npipe://")
}

/// Why a token was refused. The messages never contain the value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum TokenProblem {
    /// Nothing was typed.
    #[error("the token is empty")]
    Empty,
    /// The token has a space or a line break inside.
    #[error("the token must be one word, without spaces or line breaks")]
    Whitespace,
    /// It does not start with [`TOKEN_PREFIX`].
    #[error("that does not look like a Claude Code token (it should start with {TOKEN_PREFIX})")]
    Prefix,
}

/// A typed token: surrounding whitespace (a pasted CRLF) trimmed, then checked for its shape.
///
/// # Errors
///
/// [`TokenProblem`] when it is empty, has whitespace inside or has the wrong prefix.
pub fn parse_token(typed: &str) -> Result<Secret, TokenProblem> {
    let token = typed.trim();
    if token.is_empty() {
        Err(TokenProblem::Empty)
    } else if token.chars().any(char::is_whitespace) {
        Err(TokenProblem::Whitespace)
    } else if !token.starts_with(TOKEN_PREFIX) {
        Err(TokenProblem::Prefix)
    } else {
        Ok(Secret::new(token))
    }
}

/// What the process knows about who started it.
pub trait HostContext {
    /// Whether the variable is set.
    fn is_set(&self, name: &str) -> bool;
    /// Whether any variable starts with `prefix`.
    fn any_with_prefix(&self, prefix: &str) -> bool;
    /// The OS user name, when it can be told.
    fn os_user(&self) -> Option<String>;
}

/// Why a real run or its setup must not start, or `None` when nothing says an agent did it. These
/// are tripwires against accidental starts, not a barrier against an agent that evades them. Only
/// variables an agent's run carries count: a person's shell with the Multica CLI's own settings
/// (`MULTICA_URL`, `MULTICA_WORKSPACE`, `MULTICA_TOKEN`) is not an agent session. The reason names
/// the variable, so the person can see what tripped it.
#[must_use]
pub fn refuse_agent_context(context: &dyn HostContext) -> Option<String> {
    if let Some(name) = AGENT_MARKERS.iter().find(|name| context.is_set(name)) {
        return Some(format!(
            "real runs cannot start inside an agent session ({name} is set)"
        ));
    }
    // Fail closed (R3): when `id` cannot answer, the check cannot say the account is not the agents'.
    match context.os_user().as_deref() {
        Some(AGENT_ACCOUNT) => {
            Some("real runs cannot start as the agents' account (fogon)".to_owned())
        }
        Some(_) => None,
        None => Some("cannot tell the OS user".to_owned()),
    }
}

/// Why a [`ContainerSpec`] was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum SpecError {
    /// The host user is root: the container would run as root.
    #[error("refusing to run the container as root: use a normal user's account")]
    Root,
    /// The run root has a character that could change what `--mount` means (R2).
    #[error("the run root path has a comma, a quote, an equals sign or a control character")]
    RunRoot,
}

/// One `docker run` of the eval image, as data (E12). The adapter turns it into the flags.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContainerSpec {
    /// The container's name.
    pub name: String,
    /// The image reference, `fogon-eval:<tag>`.
    pub image: String,
    /// The user and group the container runs as: the host's.
    pub user: (u32, u32),
    /// The host directory mounted at [`EVAL_MOUNT`]: the run root.
    pub run_root: String,
    /// Non-secret variables, with their values.
    pub env: Vec<(String, String)>,
    /// Whether the token variable is passed, by name only.
    pub with_token: bool,
    /// Arguments after the image: the entrypoint's.
    pub args: Vec<String>,
}

impl ContainerSpec {
    /// A spec with the standard environment and no token.
    ///
    /// # Errors
    ///
    /// [`SpecError::Root`] when the user is root.
    pub fn new(
        name: &str,
        image: &str,
        user: (u32, u32),
        run_root: &str,
        args: &[&str],
    ) -> Result<Self, SpecError> {
        if user.0 == 0 {
            return Err(SpecError::Root);
        }
        // `--mount` is a comma-separated list of `key=value`: such a path could add options.
        if run_root
            .chars()
            .any(|c| matches!(c, ',' | '"' | '=') || c.is_control())
        {
            return Err(SpecError::RunRoot);
        }
        let env = [
            ("HOME", "/eval/home"),
            ("CARGO_NET_OFFLINE", "true"),
            ("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1"),
            ("DISABLE_TELEMETRY", "1"),
            ("DISABLE_ERROR_REPORTING", "1"),
        ];
        Ok(Self {
            name: name.to_owned(),
            image: image.to_owned(),
            user,
            run_root: run_root.to_owned(),
            env: env
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect(),
            with_token: false,
            args: args.iter().map(|a| (*a).to_owned()).collect(),
        })
    }

    /// The same spec, passing the token variable by name.
    #[must_use]
    pub fn with_token(mut self) -> Self {
        self.with_token = true;
        self
    }
}

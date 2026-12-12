//! The client of the runtime's gateway: one `POST /tools/{tool}` per call, over plain HTTP to the
//! address in `FOGON_GATEWAY_URL`. The secret of the run goes as a bearer token and never in an
//! error message.

use std::time::Duration;

use serde::Deserialize;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

/// What the agent's environment names.
const URL_VAR: &str = "FOGON_GATEWAY_URL";
const SECRET_VAR: &str = "FOGON_RUN_SECRET";
const RUN_VAR: &str = "FOGON_RUN_ID";
/// How long one call may take (the gateway allows the orchestrator two minutes).
const CALL_TIMEOUT: Duration = Duration::from_secs(150);
/// The largest answer taken, in bytes.
const MAX_ANSWER_BYTES: usize = 1024 * 1024;

/// How to reach the gateway as this run.
#[derive(Clone)]
pub(crate) struct Gateway {
    host_port: String,
    run: String,
    secret: String,
}

#[derive(Deserialize)]
struct Answer {
    content: Option<String>,
    #[serde(default)]
    is_error: bool,
    error: Option<String>,
}

/// What a tool call answered.
pub(crate) struct Reply {
    pub(crate) content: String,
    pub(crate) is_error: bool,
}

impl Gateway {
    /// Reads the run's access from the environment.
    ///
    /// # Errors
    /// A message naming the missing variable, never its value.
    pub(crate) fn from_env(env: &dyn Fn(&str) -> Option<String>) -> Result<Self, String> {
        let get = |name: &str| {
            env(name)
                .map(|v| v.trim().to_owned())
                .filter(|v| !v.is_empty())
                .ok_or_else(|| format!("{name} is not set: the tools need a run of an agent"))
        };
        let url = get(URL_VAR)?;
        let host_port = url
            .strip_prefix("http://")
            .map(|rest| rest.trim_end_matches('/').to_owned())
            .filter(|rest| !rest.is_empty() && !rest.contains('/') && !rest.contains('@'))
            .ok_or_else(|| format!("{URL_VAR} must look like http://host:port"))?;
        Ok(Self {
            host_port,
            run: get(RUN_VAR)?,
            secret: get(SECRET_VAR)?,
        })
    }

    /// Sends one tool call and reads its answer.
    pub(crate) async fn call(&self, tool: &str, arguments: &str) -> Result<Reply, String> {
        tokio::time::timeout(CALL_TIMEOUT, self.exchange(tool, arguments))
            .await
            .map_err(|_| "the gateway took too long to answer".to_owned())?
    }

    async fn exchange(&self, tool: &str, arguments: &str) -> Result<Reply, String> {
        let mut stream = TcpStream::connect(&self.host_port)
            .await
            .map_err(|e| format!("the gateway cannot be reached: {}", e.kind()))?;
        let request = format!(
            "POST /tools/{tool} HTTP/1.1\r\nHost: {}\r\nX-Fogon-Run: {}\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{arguments}",
            self.host_port,
            self.run,
            self.secret,
            arguments.len()
        );
        stream
            .write_all(request.as_bytes())
            .await
            .map_err(|e| format!("the gateway cannot be written: {}", e.kind()))?;
        let mut raw = Vec::new();
        stream
            .take(MAX_ANSWER_BYTES as u64)
            .read_to_end(&mut raw)
            .await
            .map_err(|e| format!("the gateway cannot be read: {}", e.kind()))?;
        let text = String::from_utf8_lossy(&raw);
        let (head, body) = text
            .split_once("\r\n\r\n")
            .ok_or_else(|| "the gateway answered nothing readable".to_owned())?;
        let status = head
            .split(' ')
            .nth(1)
            .and_then(|code| code.parse::<u16>().ok())
            .unwrap_or(0);
        let answer: Answer = serde_json::from_str(body)
            .map_err(|_| format!("the gateway answered {status} with something unreadable"))?;
        if status == 401 {
            return Err("the gateway refused this run: its secret is no longer valid".to_owned());
        }
        if status != 200 {
            return Err(format!(
                "the gateway refused the call ({status}): {}",
                answer.error.unwrap_or_default()
            ));
        }
        Ok(Reply {
            content: answer.content.unwrap_or_default(),
            is_error: answer.is_error,
        })
    }
}

//! A local child process as a [`Process`]: its stdout lines through a channel (so a read can be
//! dropped without losing a line), its end through a watch, and a [`Canceller`] that stops the
//! whole process group. Shared by the `host` and `sbx` launchers; they differ in how the child is
//! built and how its group is stopped.

use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use fogon_core::work::runtime::{Canceller, LaunchError, Process, ProcessExit};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;
use tokio::sync::{mpsc, watch};

/// How much of stderr is kept, from its end.
const STDERR_TAIL_BYTES: usize = 2048;
/// The longest stdout line read; a longer one is cut (the decoder skips what it cannot parse).
const MAX_LINE_BYTES: usize = 4 * 1024 * 1024;

/// How a launcher stops the group of the processes it started.
#[async_trait]
pub(crate) trait Stop: Send + Sync {
    /// SIGTERM to the group.
    async fn term(&self);
    /// SIGKILL to the group.
    async fn kill(&self);
}

/// Runs `sh -c` with one argument, discarding its output.
pub(crate) async fn shell(program: &str, args: &[&str]) {
    let _ = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .await;
}

/// Starts `command` with piped output, in a group of its own, and wires it to a [`Process`].
pub(crate) fn spawn(
    mut command: Command,
    stdin: Option<String>,
    stop: impl FnOnce(u32) -> Box<dyn Stop>,
    guard: Option<Box<dyn Send + Sync>>,
) -> Result<Box<dyn Process>, LaunchError> {
    command
        .process_group(0)
        .kill_on_drop(true)
        .stdin(if stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command
        .spawn()
        .map_err(|error| LaunchError(format!("{}: {}", "spawn", error.kind())))?;
    let pid = child.id().unwrap_or(0);
    if let (Some(text), Some(mut pipe)) = (stdin, child.stdin.take()) {
        tokio::spawn(async move {
            // The agent may exit without reading it all: a broken pipe is its business.
            let _ = pipe.write_all(text.as_bytes()).await;
            let _ = pipe.shutdown().await;
        });
    }
    let lines = pipe_stdout(child.stdout.take());
    let (tail, stderr_done) = pipe_stderr(child.stderr.take());
    let (exit_tx, exited) = watch::channel(None);
    tokio::spawn(async move {
        let _guard = guard;
        let code = child.wait().await.ok().and_then(|status| status.code());
        let _ = exit_tx.send(Some(Exited { code }));
    });
    Ok(Box::new(Local {
        lines,
        exited: exited.clone(),
        tail,
        stderr_done,
        canceller: Arc::new(GroupCanceller {
            stop: stop(pid),
            exited,
        }),
    }))
}

/// How the child ended: its code, none for a signal.
#[derive(Debug, Clone, Copy)]
struct Exited {
    code: Option<i32>,
}

/// The lines of the child's stdout, through a channel.
fn pipe_stdout(out: Option<tokio::process::ChildStdout>) -> mpsc::Receiver<String> {
    let (lines_tx, lines) = mpsc::channel(256);
    if let Some(out) = out {
        tokio::spawn(async move {
            let mut reader = BufReader::new(out);
            let mut buf = Vec::new();
            loop {
                buf.clear();
                match (&mut reader)
                    .take(MAX_LINE_BYTES as u64)
                    .read_until(b'\n', &mut buf)
                    .await
                {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {
                        let line = String::from_utf8_lossy(&buf).trim_end().to_owned();
                        if lines_tx.send(line).await.is_err() {
                            break;
                        }
                    }
                }
            }
        });
    }
    lines
}

/// The end of the child's stderr, kept up to date, and the task that reads it.
fn pipe_stderr(
    err: Option<tokio::process::ChildStderr>,
) -> (Arc<Mutex<String>>, Option<tokio::task::JoinHandle<()>>) {
    let tail = Arc::new(Mutex::new(String::new()));
    let done = err.map(|mut err| {
        let tail = tail.clone();
        tokio::spawn(async move {
            let mut chunk = [0_u8; 1024];
            while let Ok(n) = err.read(&mut chunk).await {
                if n == 0 {
                    break;
                }
                if let Ok(mut text) = tail.lock() {
                    text.push_str(&String::from_utf8_lossy(&chunk[..n]));
                    let mut at = text.len().saturating_sub(STDERR_TAIL_BYTES);
                    while !text.is_char_boundary(at) {
                        at += 1;
                    }
                    text.drain(..at);
                }
            }
        })
    });
    (tail, done)
}

struct Local {
    lines: mpsc::Receiver<String>,
    exited: watch::Receiver<Option<Exited>>,
    tail: Arc<Mutex<String>>,
    stderr_done: Option<tokio::task::JoinHandle<()>>,
    canceller: Arc<GroupCanceller>,
}

#[async_trait]
impl Process for Local {
    async fn next_line(&mut self) -> Option<String> {
        self.lines.recv().await
    }

    async fn wait(&mut self) -> ProcessExit {
        let code = match self.exited.wait_for(Option::is_some).await {
            Ok(value) => value.and_then(|exited| exited.code),
            Err(_) => None,
        };
        if let Some(done) = self.stderr_done.take() {
            let _ = tokio::time::timeout(Duration::from_secs(2), done).await;
        }
        let stderr_tail = self
            .tail
            .lock()
            .map_or_else(|_| String::new(), |text| text.clone());
        ProcessExit { code, stderr_tail }
    }

    fn canceller(&self) -> Arc<dyn Canceller> {
        self.canceller.clone()
    }
}

struct GroupCanceller {
    stop: Box<dyn Stop>,
    exited: watch::Receiver<Option<Exited>>,
}

impl GroupCanceller {
    async fn gone(&self, within: Duration) -> bool {
        let mut exited = self.exited.clone();
        tokio::time::timeout(within, exited.wait_for(Option::is_some))
            .await
            .is_ok()
    }
}

#[async_trait]
impl Canceller for GroupCanceller {
    async fn terminate(&self, grace: Duration) {
        if self.exited.borrow().is_some() {
            return;
        }
        if !grace.is_zero() {
            self.stop.term().await;
            if self.gone(grace).await {
                return;
            }
        }
        self.stop.kill().await;
        self.gone(Duration::from_secs(5)).await;
    }
}

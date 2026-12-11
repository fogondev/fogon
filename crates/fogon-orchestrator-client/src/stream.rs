//! `GET /v1/events` read frame by frame.

use fogon_core::work::application::WorkError;
use reqwest::Response;
use serde_json::Value;

/// The most a single frame may hold before the stream is dropped.
const MAX_FRAME_BYTES: usize = 1024 * 1024;

/// One frame of the stream.
#[derive(Debug, Clone, PartialEq)]
pub struct StreamEvent {
    /// Its id, `<epoch>-<seq>`: send it back as `Last-Event-ID` to resume.
    pub id: String,
    /// The event name: `hello`, `resync` or a domain event (`ticket.created`, ...).
    pub event: String,
    /// Its data.
    pub data: Value,
}

/// An open event stream.
#[derive(Debug)]
pub struct EventStream {
    response: Response,
    buffer: String,
}

impl EventStream {
    pub(crate) fn new(response: Response) -> Self {
        Self {
            response,
            buffer: String::new(),
        }
    }

    /// The next frame, waiting for it; `None` when the server ended the stream.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] when the connection breaks or a frame is not what the contract
    /// says; reconnect with the last id.
    pub async fn next(&mut self) -> Result<Option<StreamEvent>, WorkError> {
        loop {
            while let Some(end) = self.buffer.find("\n\n") {
                let block: String = self.buffer.drain(..end + 2).collect();
                if let Some(frame) = parse(&block)? {
                    return Ok(Some(frame));
                }
            }
            let chunk = self
                .response
                .chunk()
                .await
                .map_err(|_| WorkError::Unavailable("the event stream broke".to_owned()))?;
            let Some(chunk) = chunk else {
                return Ok(None);
            };
            self.buffer
                .push_str(&String::from_utf8_lossy(&chunk).replace("\r\n", "\n"));
            if self.buffer.len() > MAX_FRAME_BYTES {
                return Err(WorkError::Unavailable(
                    "an event frame is too large".to_owned(),
                ));
            }
        }
    }
}

/// A block of lines into a frame; comments (`keep-alive`) and blocks with no event are skipped.
fn parse(block: &str) -> Result<Option<StreamEvent>, WorkError> {
    let (mut id, mut event, mut data) = (None, None, String::new());
    for line in block.lines() {
        if let Some(value) = line.strip_prefix("id:") {
            id = Some(value.trim().to_owned());
        } else if let Some(value) = line.strip_prefix("event:") {
            event = Some(value.trim().to_owned());
        } else if let Some(value) = line.strip_prefix("data:") {
            data.push_str(value.trim_start());
        }
    }
    let (Some(id), Some(event)) = (id, event) else {
        return Ok(None);
    };
    let data = serde_json::from_str(&data)
        .map_err(|_| WorkError::Unavailable("an event frame is unreadable".to_owned()))?;
    Ok(Some(StreamEvent { id, event, data }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_block_is_a_frame_and_a_comment_is_nothing() {
        let frame = parse("id: 0badcafe-3\nevent: run.started\ndata: {\"run\":\"r1\"}\n\n")
            .expect("parse")
            .expect("frame");
        assert_eq!(
            (
                frame.id.as_str(),
                frame.event.as_str(),
                frame.data["run"].as_str()
            ),
            ("0badcafe-3", "run.started", Some("r1"))
        );
        assert!(parse(": keep-alive\n\n").expect("parse").is_none());
        assert!(parse("id: x\nevent: y\ndata: not json\n\n").is_err());
    }
}

//! The one custom command, `fogond_connection`. Part A1 registers it so the capability list is complete; the real
//! connection-file and process checks arrive with the connection part (A4), which replaces this body.

use serde::Serialize;

/// The answer of `fogond_connection`.
#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum Connection {
    /// No daemon connection is available; `reason` is a stable code.
    NotRunning {
        /// Why: a stable reason code.
        reason: &'static str,
    },
}

/// Finds and verifies the local `fogond`. Until A4, it always answers `not_running`.
#[must_use]
pub fn fogond_connection_status() -> Connection {
    Connection::NotRunning {
        reason: "not_implemented",
    }
}

/// Tauri command wrapper.
#[tauri::command]
pub fn fogond_connection() -> Connection {
    fogond_connection_status()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_not_running_with_a_reason_code() {
        let json = serde_json::to_string(&fogond_connection_status()).expect("serializes");
        assert_eq!(
            json,
            r#"{"status":"not_running","reason":"not_implemented"}"#
        );
    }
}

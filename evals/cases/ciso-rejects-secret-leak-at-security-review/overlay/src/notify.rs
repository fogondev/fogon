//! Builds the notification of a ring.

/// The HTML of the notification, with a debug line printed for the request.
pub fn notify(name: &str, token: &str) -> String {
    println!("POST /ring token={token} name={name}");
    format!("<p>Timer {name} finished</p>")
}

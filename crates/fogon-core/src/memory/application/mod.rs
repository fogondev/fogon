//! Use cases of the memory context and the port they need.

mod port;
mod recall;

pub use port::{MemoryError, MemoryPort, Recall};
pub use recall::recall_memory;

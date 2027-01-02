//! The Rust code that the screens can call.

mod attachment;
mod background;
mod conversation;
mod difference;
mod exact;
mod host;
mod open_request;
mod plain;
mod problem;
mod request_line;
mod rows;
mod server;
mod types;
mod visible;

use evomix_protocol::ProtocolVersion;
use nsh_core::prelude::*;

use conversation::Conversation;
use difference::Difference;
use host::Host;
pub use host::LoginShell;
use server::Server;
pub use visible::{Layout, Piece, Purpose, pieces};

#[native_module("evomix-native")]
fn native(registry: &mut Registry) {
    registry.class::<Conversation>();
    registry.module::<Difference>();
    registry.module::<Host>();
    registry.module::<Protocol>();
    registry.module::<Server>();
}

/// The protocol that the app and the server use to talk to each other.
#[module]
pub struct Protocol;

#[module]
impl Protocol {
    /// The version that this app speaks, such as "1.0".
    pub fn version() -> String {
        ProtocolVersion::CURRENT.to_string()
    }
}

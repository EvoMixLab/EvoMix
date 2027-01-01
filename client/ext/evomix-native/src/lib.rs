//! The Rust code that the screens can call.

mod background;
mod conversation;
mod host;
mod plain;
mod problem;
mod rows;
mod server;
mod terminal;
mod types;

use evomix_protocol::ProtocolVersion;
use nsh_core::prelude::*;

use conversation::Conversation;
use host::Host;
pub use host::LoginShell;
use server::Server;
pub use terminal::{ShellTerminal, TerminalNews, terminal_view};

#[native_module("evomix-native")]
fn native(registry: &mut Registry) {
    registry.class::<Conversation>();
    registry.module::<Host>();
    registry.module::<Protocol>();
    registry.module::<Server>();
    registry.register::<ShellTerminal>();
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

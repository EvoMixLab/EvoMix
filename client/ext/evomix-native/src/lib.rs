//! The Rust code that the screens can call.

mod background;
mod host;
mod problem;
mod server;
mod types;

use evomix_protocol::ProtocolVersion;
use nsh_core::prelude::*;

use host::Host;
pub use host::LoginShell;
use server::Server;

#[native_module("evomix-native")]
fn native(registry: &mut Registry) {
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

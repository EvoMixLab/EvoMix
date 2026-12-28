//! The Rust code that the screens can call.

use evomix_protocol::ProtocolVersion;
use nsh_core::prelude::*;

#[native_module("evomix-native")]
fn native(registry: &mut Registry) {
    registry.module::<Protocol>();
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

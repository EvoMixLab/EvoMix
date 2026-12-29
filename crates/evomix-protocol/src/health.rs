use std::fmt;

use serde::{Deserialize, Serialize};

use crate::{IncompatibleVersion, ProtocolVersion};

/// The answer to `GET /health`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Health {
    pub protocol: ProtocolVersion,
    /// The names of the services that the server needs and cannot reach.
    pub unreachable: Vec<String>,
}

/// The only part of the message that every version has to keep.
#[derive(Deserialize)]
struct Peer {
    protocol: ProtocolVersion,
}

impl Health {
    /// Reads the answer of a server, which may speak another version.
    pub fn read(body: &[u8]) -> Result<Self, HealthError> {
        let peer: Peer = serde_json::from_slice(body).map_err(HealthError::Unreadable)?;
        ProtocolVersion::CURRENT
            .check_peer(peer.protocol)
            .map_err(HealthError::Incompatible)?;
        serde_json::from_slice(body).map_err(HealthError::Unreadable)
    }
}

#[derive(Debug)]
pub enum HealthError {
    Incompatible(IncompatibleVersion),
    Unreadable(serde_json::Error),
}

impl fmt::Display for HealthError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Incompatible(versions) => versions.fmt(formatter),
            Self::Unreadable(error) => write!(formatter, "not a health message: {error}"),
        }
    }
}

impl std::error::Error for HealthError {}

#[cfg(test)]
mod tests {
    use super::*;

    fn health(unreachable: &[&str]) -> Health {
        Health {
            protocol: ProtocolVersion::CURRENT,
            unreachable: unreachable.iter().map(ToString::to_string).collect(),
        }
    }

    #[test]
    fn the_message_has_a_fixed_form() -> Result<(), serde_json::Error> {
        assert_eq!(
            serde_json::to_string(&health(&["Redis"]))?,
            r#"{"protocol":{"major":1,"minor":0},"unreachable":["Redis"]}"#
        );
        Ok(())
    }

    #[test]
    fn a_message_is_read_as_it_was_sent() -> Result<(), Box<dyn std::error::Error>> {
        for health in [health(&[]), health(&["PostgreSQL", "Redis"])] {
            assert_eq!(Health::read(&serde_json::to_vec(&health)?)?, health);
        }
        Ok(())
    }

    #[test]
    fn a_newer_minor_version_may_add_fields() -> Result<(), HealthError> {
        let body = br#"{"protocol":{"major":1,"minor":7},"unreachable":[],"new":1}"#;

        assert_eq!(Health::read(body)?.protocol.minor, 7);
        Ok(())
    }

    #[test]
    fn another_major_version_is_named_even_when_the_rest_of_the_message_is_different() {
        let body = br#"{"protocol":{"major":2,"minor":0},"services":{}}"#;

        let Err(HealthError::Incompatible(versions)) = Health::read(body) else {
            panic!("the version must be read first");
        };
        assert_eq!(versions.peer, ProtocolVersion { major: 2, minor: 0 });
    }

    #[test]
    fn an_answer_that_is_not_a_health_message_is_unreadable() {
        for body in [
            &b"<html></html>"[..],
            b"",
            b"{}",
            br#"{"protocol":"1.0","unreachable":[]}"#,
            br#"{"protocol":{"major":1,"minor":0}}"#,
        ] {
            assert!(
                matches!(Health::read(body), Err(HealthError::Unreadable(_))),
                "{}",
                String::from_utf8_lossy(body)
            );
        }
    }
}

use std::fmt;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProtocolVersion {
    pub major: u16,
    pub minor: u16,
}

impl ProtocolVersion {
    pub const CURRENT: Self = Self { major: 1, minor: 0 };

    pub fn check_peer(self, peer: Self) -> Result<(), IncompatibleVersion> {
        if self.major == peer.major {
            Ok(())
        } else {
            Err(IncompatibleVersion { own: self, peer })
        }
    }
}

impl fmt::Display for ProtocolVersion {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}.{}", self.major, self.minor)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IncompatibleVersion {
    pub own: ProtocolVersion,
    pub peer: ProtocolVersion,
}

impl fmt::Display for IncompatibleVersion {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let outdated = if self.own.major < self.peer.major {
            "this side"
        } else {
            "the other side"
        };
        write!(
            formatter,
            "protocol {} does not work with protocol {}: update {outdated}",
            self.own, self.peer
        )
    }
}

impl std::error::Error for IncompatibleVersion {}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(own: (u16, u16), peer: (u16, u16)) -> Result<(), String> {
        let [own, peer] = [own, peer].map(|(major, minor)| ProtocolVersion { major, minor });
        own.check_peer(peer).map_err(|error| error.to_string())
    }

    #[test]
    fn versions_with_the_same_major_number_work_together() {
        assert_eq!(check((1, 0), (1, 7)), Ok(()));
        assert_eq!(check((1, 7), (1, 0)), Ok(()));
    }

    #[test]
    fn a_newer_peer_is_refused_until_this_side_updates() {
        assert_eq!(
            check((1, 4), (2, 0)),
            Err("protocol 1.4 does not work with protocol 2.0: update this side".to_owned())
        );
    }

    #[test]
    fn an_older_peer_is_refused_until_it_updates() {
        assert_eq!(
            check((2, 0), (1, 4)),
            Err("protocol 2.0 does not work with protocol 1.4: update the other side".to_owned())
        );
    }
}

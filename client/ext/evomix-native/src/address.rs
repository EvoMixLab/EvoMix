//! The address of a web page, with the part that decides who is behind it.

#[cfg(test)]
mod tests;

use std::ops::Range;

use nsh_core::prelude::*;
use url::Url;

use crate::exact::{Exact, Role};

/// An address in three parts.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct Address {
    /// What stands before the host, such as "https://".
    pub start: Exact,
    /// Who gets what is sent there, such as "example.com".
    pub host: Exact,
    /// What stands after the host, such as "/index.html".
    pub end: Exact,
    /// The host as computers write it, if people could take it for another one.
    #[prop(nullable)]
    pub technical: Option<String>,
}

impl Address {
    /// Only the host, for a connection that has no address.
    pub fn of_host(host: &str, whole: bool) -> Self {
        let address = Self::new(&format!("https://{host}"), true);
        // A host alone has neither a name in front of it nor a path.
        let is_host = address.host.original.as_deref() == Some(host);
        let technical = address.technical.filter(|_| is_host);
        Self {
            start: part("", whole),
            host: part(host, whole),
            end: part("", whole),
            technical,
        }
    }

    /// Without `whole`, a part that is too long has a gap.
    pub fn new(address: &str, whole: bool) -> Self {
        let technical = host_of(address);
        let place = technical.as_ref().and_then(|_| place_of_host(address));
        // Nobody should take a part for the host that is none.
        let place = place.filter(|place| {
            let alone = host_of(&format!("http://{}/", &address[place.clone()]));
            alone.is_some() && alone == technical
        });
        let place = place.unwrap_or(address.len()..address.len());
        let (start, host) = (&address[..place.start], &address[place.clone()]);
        Self {
            start: part(start, whole),
            host: part(host, whole),
            end: part(&address[place.end..], whole),
            technical: technical.filter(|technical| !technical.eq_ignore_ascii_case(host)),
        }
    }
}

fn part(text: &str, whole: bool) -> Exact {
    Exact::new(text, Role::Name, whole)
}

/// The host as a browser understands it.
fn host_of(address: &str) -> Option<String> {
    Url::parse(address).ok()?.host_str().map(str::to_owned)
}

/// Where the host stands in the address of a web page. Browsers take a backslash for a slash, and
/// count neither how many slashes there are nor line breaks between them.
fn place_of_host(address: &str) -> Option<Range<usize>> {
    let scheme = address.find(':')? + 1;
    let rest = address[scheme..].trim_start_matches(['/', '\\', '\t', '\n', '\r']);
    let start = address.len() - rest.len();
    let authority = rest.split(['/', '\\', '?', '#']).next()?;
    let start = start + authority.rfind('@').map_or(0, |at| at + 1);
    let host = &authority[authority.rfind('@').map_or(0, |at| at + 1)..];
    let length = match host.find(']') {
        Some(bracket) if host.starts_with('[') => bracket + 1,
        _ => host.find(':').unwrap_or(host.len()),
    };
    Some(start..start + length)
}

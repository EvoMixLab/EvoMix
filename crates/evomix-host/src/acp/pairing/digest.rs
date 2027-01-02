//! Short fingerprints of tool inputs, so open calls keep no whole input in memory.

use std::collections::hash_map::RandomState;
use std::hash::BuildHasher;

use serde_json::Value;

use super::canonical_json;

/// A digest of a call's canonical input and of each of its top-level fields.
///
/// Two digests are equal when their whole-input digests are, whatever order their fields were read in.
#[derive(Debug, Clone)]
pub(super) struct InputDigest {
    whole: u64,
    fields: Vec<(String, u64)>,
}

impl PartialEq for InputDigest {
    fn eq(&self, other: &Self) -> bool {
        self.whole == other.whole
    }
}

impl Eq for InputDigest {}

impl InputDigest {
    pub(super) fn of(hasher: &RandomState, input: &Value) -> Self {
        let whole = hasher.hash_one(canonical_json(input));
        let fields = request_fields(hasher, input);
        Self { whole, fields }
    }

    /// The digest of the whole input, so equal inputs are found without their text.
    pub(super) fn whole(&self) -> u64 {
        self.whole
    }

    fn field(&self, name: &str) -> Option<u64> {
        self.fields
            .iter()
            .find(|(field, _)| field == name)
            .map(|(_, digest)| *digest)
    }
}

/// The top-level fields of an input with the digest of each value; the keys of a JSON object are unique.
pub(super) fn request_fields(hasher: &RandomState, value: &Value) -> Vec<(String, u64)> {
    value
        .as_object()
        .into_iter()
        .flatten()
        .map(|(name, field)| (name.clone(), hasher.hash_one(canonical_json(field))))
        .collect()
}

/// How many fields of `request` have the same name and value as in `input`.
pub(super) fn unchanged_fields(request: &[(String, u64)], input: &InputDigest) -> usize {
    request
        .iter()
        .filter(|(name, digest)| input.field(name) == Some(*digest))
        .count()
}

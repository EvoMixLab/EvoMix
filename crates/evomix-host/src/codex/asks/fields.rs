use evomix_protocol::Detail;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

/// The fields of a request, in the order of Codex. Whoever understands one takes it out. What is left
/// becomes details, so that the person sees everything that they allow.
#[derive(Default, Deserialize)]
pub struct Fields(Map<String, Value>);

/// Why nobody can be asked.
pub enum Unclear {
    /// The name of a request that EvoMix does not know.
    Unknown(String),
    /// What is missing, or cannot be read.
    Incomplete(String),
    TooBig,
    /// Codex waits for another request with the same name.
    Double,
}

impl Fields {
    /// `None` also for a field that is null.
    pub fn take<T: DeserializeOwned>(&mut self, name: &str) -> Result<Option<T>, Unclear> {
        let value = self.0.shift_remove(name).unwrap_or_default();
        serde_json::from_value(value).map_err(|error| {
            Unclear::Incomplete(format!("EvoMix cannot read its `{name}`: {error}"))
        })
    }

    pub fn need<T: DeserializeOwned>(&mut self, name: &str) -> Result<T, Unclear> {
        let missing = || Unclear::Incomplete(format!("The request has no `{name}`."));
        self.take(name)?.ok_or_else(missing)
    }

    pub fn is(&self, name: &str, value: &str) -> bool {
        self.0.get(name).is_some_and(|field| field == value)
    }

    /// For what changes nothing about what the person allows.
    pub fn leave_out(&mut self, names: &[&str]) {
        for name in names {
            self.0.shift_remove(*name);
        }
    }

    pub fn details(self) -> impl Iterator<Item = Detail> {
        let known = self.0.into_iter().filter(|(_, value)| !value.is_null());
        known.map(|(name, value)| {
            let value = match value {
                Value::String(text) => text,
                value => value.to_string(),
            };
            Detail { name, value }
        })
    }
}

impl Unclear {
    /// What the conversation says about the request.
    pub fn explain(self) -> String {
        match self {
            Self::Unknown(name) => {
                format!(
                    "Codex asked for something that EvoMix cannot show.\nEvoMix refused it.\n{name}"
                )
            }
            Self::Incomplete(missing) => {
                format!(
                    "Codex asked without saying what it wants to do.\nEvoMix refused it.\n{missing}"
                )
            }
            Self::TooBig => {
                "Codex asked for something that is too big to show.\nEvoMix refused it.".to_owned()
            }
            Self::Double => {
                "Codex used one name for two requests, so an answer could reach the wrong one.\n\
                 EvoMix refused both."
                    .to_owned()
            }
        }
    }
}

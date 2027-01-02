//! The fields of what an agent asks a person, and why nobody can be asked.

use evomix_protocol::{AgentKind, Detail, Request};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

/// The most bytes that a request can have in its stored form.
const LARGEST: usize = 32 << 20;

/// The fields of a request, in the order of the agent. Whoever understands one takes it out. What is
/// left becomes details, so that the person sees everything that they allow.
#[derive(Default, Deserialize)]
pub struct Fields(Map<String, Value>);

/// Why nobody can be asked.
pub enum Unclear {
    /// What EvoMix does not know: the kind of the request, or something in it.
    Unknown(String),
    /// What is missing, or cannot be read.
    Incomplete(String),
    TooBig,
    /// The agent waits for another request with the same name.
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
        self.take(name)?.ok_or_else(|| Unclear::missing(name))
    }

    pub fn get(&self, name: &str) -> &Value {
        self.0.get(name).unwrap_or(&Value::Null)
    }

    /// For what the agent means but does not say.
    pub fn set(&mut self, name: &str, value: &str) {
        self.0.insert(name.to_owned(), Value::from(value));
    }

    /// For what changes nothing about what the person allows.
    pub fn leave_out(&mut self, names: &[&str]) {
        for name in names {
            self.0.shift_remove(*name);
        }
    }

    pub fn details(self) -> impl Iterator<Item = Detail> {
        let known = self.0.into_iter().filter(|(_, value)| !value.is_null());
        known.map(detail)
    }

    /// For the input of a tool, which also gets what is null.
    pub fn all(self) -> Vec<Detail> {
        self.0.into_iter().map(detail).collect()
    }
}

fn detail((name, value): (String, Value)) -> Detail {
    let value = match value {
        Value::String(text) => text,
        value => value.to_string(),
    };
    Detail { name, value }
}

impl Unclear {
    pub fn missing(name: &str) -> Self {
        Self::Incomplete(format!("The request has no `{name}`."))
    }

    pub fn unreadable(name: &str) -> Self {
        Self::Incomplete(format!("EvoMix cannot read its `{name}`."))
    }

    /// Fails if the request is too big for anybody to look at.
    pub fn check_size(request: &Request) -> Result<(), Self> {
        let form = serde_json::to_string(request).unwrap_or_default();
        if form.len() > LARGEST {
            return Err(Self::TooBig);
        }
        Ok(())
    }

    /// What the conversation says about the request.
    pub fn explain(self, agent: AgentKind) -> String {
        let agent = agent.name();
        match self {
            Self::Unknown(name) => format!(
                "{agent} asked for something that EvoMix cannot show.\nEvoMix refused it.\n{name}"
            ),
            Self::Incomplete(missing) => format!(
                "{agent} asked without saying what it wants to do.\nEvoMix refused it.\n{missing}"
            ),
            Self::TooBig => {
                format!("{agent} asked for something that is too big to show.\nEvoMix refused it.")
            }
            Self::Double => format!(
                "{agent} used one name for two requests, so an answer could reach the wrong one.\n\
                 EvoMix refused both."
            ),
        }
    }
}

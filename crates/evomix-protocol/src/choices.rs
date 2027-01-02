/// What a person chose for a session. What is missing, the agent's own configuration decides.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Choices {
    pub mode: Option<Mode>,
    pub model: Option<String>,
    /// How hard the model thinks, such as `high`. Which words work depends on the model.
    pub effort: Option<String>,
}

/// What an agent does by itself, and when it asks. Every agent has some of these.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// It asks before it changes anything.
    ReadOnly,
    /// It asks before changes and commands.
    Manual,
    /// It changes files in its folder, and asks before most commands.
    AcceptEdits,
    /// It makes a plan before it edits. Its commands can still change files.
    Plan,
    /// It works by itself, and rarely asks.
    Auto,
    /// It does everything without asking.
    FullAccess,
}

impl Mode {
    /// Its name in the database.
    #[must_use]
    pub const fn stored(self) -> &'static str {
        match self {
            Self::ReadOnly => "read_only",
            Self::Manual => "manual",
            Self::AcceptEdits => "accept_edits",
            Self::Plan => "plan",
            Self::Auto => "auto",
            Self::FullAccess => "full_access",
        }
    }

    #[must_use]
    pub fn from_stored(name: &str) -> Option<Self> {
        let careful = [Self::ReadOnly, Self::Manual, Self::AcceptEdits];
        let all = [Self::Plan, Self::Auto, Self::FullAccess];
        let mut all = careful.into_iter().chain(all);
        all.find(|mode| mode.stored() == name)
    }
}

/// What an agent has told since its last start, and since it got a message with another choice.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Uses {
    pub mode: Option<UsedMode>,
    pub model: Option<String>,
    pub effort: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UsedMode {
    Known(Mode),
    /// One that EvoMix does not offer, by the agent's own name.
    Named(String),
    /// Settings of the person that are none of the agent's modes.
    Own,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Databases have these names, so a change here makes their sessions unreadable.
    #[test]
    fn modes_keep_their_stored_names() {
        for (mode, stored) in [
            (Mode::ReadOnly, "read_only"),
            (Mode::Manual, "manual"),
            (Mode::AcceptEdits, "accept_edits"),
            (Mode::Plan, "plan"),
            (Mode::Auto, "auto"),
            (Mode::FullAccess, "full_access"),
        ] {
            assert_eq!(mode.stored(), stored);
            assert_eq!(Mode::from_stored(stored), Some(mode));
        }
        assert_eq!(Mode::from_stored("Auto"), None);
    }
}

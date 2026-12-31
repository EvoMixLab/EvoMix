use std::path::Path;

use evomix_host::StoreError;
use nsh_core::prelude::*;

/// Something that a person has to know about, and can often do something about.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct Problem {
    /// What has happened.
    pub code: ProblemCode,
    /// The file or folder that it is about.
    #[prop(nullable)]
    pub path: Option<String>,
    /// What the system or the agent said, in English.
    #[prop(nullable)]
    pub reason: Option<String>,
}

/// What can go wrong between the screens and the host.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PropEnum)]
pub enum ProblemCode {
    /// Another copy of EvoMix has the sessions open.
    InUse,
    /// A newer EvoMix has saved the sessions.
    Newer,
    /// The file with the sessions is broken.
    Damaged,
    /// The sessions cannot be read or saved for another reason, such as a full disk.
    Database,
}

impl Problem {
    /// Every problem on its way to a screen comes through here. The log gets only its code, because
    /// the rest can hold names of folders.
    pub fn new(code: ProblemCode, path: Option<&Path>, reason: Option<String>) -> Self {
        log::warn!("the app has a problem: {code:?}");
        let path = path.map(|path| path.display().to_string());
        Self { code, path, reason }
    }
}

impl From<StoreError> for Problem {
    fn from(error: StoreError) -> Self {
        let (code, path, reason) = match error {
            StoreError::InUse { path } => (ProblemCode::InUse, path, None),
            StoreError::Newer { path } => (ProblemCode::Newer, path, None),
            StoreError::Damaged { path, reason } => (ProblemCode::Damaged, path, Some(reason)),
            StoreError::Failed { path, reason } => (ProblemCode::Database, path, Some(reason)),
        };
        Self::new(code, Some(&path), reason)
    }
}

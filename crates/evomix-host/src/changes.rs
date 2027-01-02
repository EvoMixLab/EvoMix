//! What an agent has changed in a folder. The host takes a snapshot of the folder before and after the
//! agent works, with the person's own `git`, but without anything that a repository sets up.

mod git;
mod roots;
mod settings;

pub use git::{Git, GitError};
pub use roots::{Around, GitFolder, Root, repository_in, root_around};
pub use settings::Settings;

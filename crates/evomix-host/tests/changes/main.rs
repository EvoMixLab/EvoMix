//! Snapshots of folders with the person's own `git`, in repositories that each test makes for itself.

mod folders;
mod git;
mod hostile;
mod limits;
mod meanwhile;
mod names;
mod roots;
mod settings;
mod snapshots;
mod speed;
mod stores;
mod support;
mod tries;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

//! Snapshots of folders with the person's own `git`, in repositories that each test makes for itself.

mod git;
mod roots;
mod settings;
mod support;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

//! What people add to messages, from the file to its copy and its record.

mod add;
mod cleanup;
mod convert;
mod names;
mod refuse;
mod remove;
mod support;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

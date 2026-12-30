//! What people add to messages, from the file to its copy and its record.

mod add;
mod convert;
mod refuse;
mod support;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

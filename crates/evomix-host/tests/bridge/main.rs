mod agent;
mod hooks;
mod integration;
mod link;
mod notices;
mod open;
mod prompt_errors;
mod prompts;
mod replay;
mod requests;
mod stand_in;
mod talk;
mod tools;
mod updates;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

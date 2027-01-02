mod answers;
mod asks;
mod choices;
mod hooks;
mod messages;
mod protocol;
mod real;
mod recorded;
mod replay;
mod thread;
mod turns;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

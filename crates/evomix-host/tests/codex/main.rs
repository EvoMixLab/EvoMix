mod protocol;
mod real;
mod recorded;
mod replay;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

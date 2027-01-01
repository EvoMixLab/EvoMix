//! A terminal on a screen without a window, with the real host and real programs.

mod shows;
mod window;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

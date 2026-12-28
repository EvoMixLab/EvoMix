use std::process::ExitCode;

use evomix_protocol::ProtocolVersion;

fn main() -> ExitCode {
    let arguments: Vec<_> = std::env::args_os().skip(1).collect();
    if arguments != ["--version"] {
        eprintln!("usage: evomix-server --version");
        return ExitCode::from(2);
    }
    println!(
        "evomix-server {}, protocol {}",
        env!("CARGO_PKG_VERSION"),
        ProtocolVersion::CURRENT
    );
    ExitCode::SUCCESS
}

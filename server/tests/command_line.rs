use std::io;
use std::process::{Command, Output};

fn evomix_server(arguments: &[&str]) -> io::Result<Output> {
    Command::new(env!("CARGO_BIN_EXE_evomix-server"))
        .args(arguments)
        .output()
}

#[test]
fn version_names_the_program_and_the_protocol() -> io::Result<()> {
    let output = evomix_server(&["--version"])?;

    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        concat!(
            "evomix-server ",
            env!("CARGO_PKG_VERSION"),
            ", protocol 1.0\n"
        )
    );
    assert!(output.status.success());
    Ok(())
}

#[test]
fn other_arguments_are_refused_with_the_usage() -> io::Result<()> {
    for arguments in [&[][..], &["--verison"], &["--version", "extra"]] {
        let output = evomix_server(arguments)?;

        assert_eq!(output.status.code(), Some(2), "arguments: {arguments:?}");
        assert_eq!(String::from_utf8_lossy(&output.stdout), "");
        assert_eq!(
            String::from_utf8_lossy(&output.stderr),
            "usage: evomix-server --version\n"
        );
    }
    Ok(())
}

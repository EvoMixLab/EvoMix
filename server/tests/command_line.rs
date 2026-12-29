use std::io;
use std::net::TcpListener;
use std::process::{Command, Output};

const SETTINGS: [(&str, &str); 3] = [
    ("LISTEN_ADDRESS", "127.0.0.1:0"),
    ("DATABASE_URL", "postgres://user:secret@127.0.0.1:1/evomix"),
    ("REDIS_URL", "redis://:secret@127.0.0.1:1"),
];

fn evomix_server(arguments: &[&str], settings: &[(&str, &str)]) -> io::Result<Output> {
    Command::new(env!("CARGO_BIN_EXE_evomix-server"))
        .args(arguments)
        .env_clear()
        .envs(settings.iter().copied())
        .output()
}

/// Starts the server with one setting changed, and returns what it says before it stops.
fn refusal(name: &str, value: Option<&str>) -> io::Result<String> {
    let mut settings = SETTINGS.to_vec();
    settings.retain(|(other, _)| *other != name);
    settings.extend(value.map(|value| (name, value)));
    let output = evomix_server(&[], &settings)?;

    assert_eq!(output.status.code(), Some(1), "{name}: {value:?}");
    Ok(String::from_utf8_lossy(&output.stderr).into_owned())
}

#[test]
fn version_names_the_program_and_the_protocol() -> io::Result<()> {
    let output = evomix_server(&["--version"], &[])?;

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
    for arguments in [&["--verison"][..], &["--version", "extra"]] {
        let output = evomix_server(arguments, &SETTINGS)?;

        assert_eq!(output.status.code(), Some(2), "arguments: {arguments:?}");
        assert_eq!(String::from_utf8_lossy(&output.stdout), "");
        assert_eq!(
            String::from_utf8_lossy(&output.stderr),
            "usage: evomix-server [--version]\n"
        );
    }
    Ok(())
}

#[test]
fn a_missing_setting_is_named() -> io::Result<()> {
    for (name, _) in SETTINGS {
        for value in [None, Some("")] {
            let message = refusal(name, value)?;

            assert!(
                message.starts_with(&format!("evomix-server: {name} is not set")),
                "{message}"
            );
        }
    }
    Ok(())
}

#[test]
fn an_address_in_use_is_named() -> io::Result<()> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let address = listener.local_addr()?.to_string();
    let message = refusal("LISTEN_ADDRESS", Some(&address))?;

    assert!(
        message.starts_with(&format!("evomix-server: cannot listen on {address}: ")),
        "{message}"
    );
    Ok(())
}

#[test]
fn an_invalid_setting_is_named_without_its_password() -> io::Result<()> {
    for (name, value) in [
        ("LISTEN_ADDRESS", "secret"),
        ("LISTEN_ADDRESS", "127.0.0.1"),
        ("DATABASE_URL", "secret"),
        ("DATABASE_URL", "redis://user:secret@127.0.0.1:1"),
        ("DATABASE_URL", "postgres://user:secret@127.0.0.1:port"),
        ("REDIS_URL", "secret"),
        ("REDIS_URL", "postgres://user:secret@127.0.0.1:1"),
        ("REDIS_URL", "redis://user:secret@127.0.0.1:port"),
        ("REDIS_URL", "rediss://user:secret@127.0.0.1:1"),
    ] {
        let message = refusal(name, Some(value))?;

        assert!(
            message.starts_with(&format!("evomix-server: {name} is not valid")),
            "{value}: {message}"
        );
        assert!(!message.contains("secret"), "{message}");
    }
    Ok(())
}

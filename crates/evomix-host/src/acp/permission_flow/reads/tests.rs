use std::fs;
use std::os::unix::fs::symlink;

use super::{UNCLEAR, real};

type TestResult = Result<(), Box<dyn std::error::Error + Send + Sync>>;

/// Otherwise an agent could send a request to another computer before the person has answered.
#[test]
fn nothing_in_an_unclear_folder_is_looked_up() -> TestResult {
    let folder = tempfile::tempdir()?;
    let root = folder.path().canonicalize()?;
    let network = root.join("net");
    fs::create_dir(&network)?;
    // Whoever looks it up learns where it leads.
    symlink("../other", network.join("server"))?;
    symlink("net/server/notes", root.join("link"))?;
    for name in ["net/server/notes", "link"] {
        let path = root.join(name);
        assert_eq!(real(&path, &["/net"])?, root.join("other/notes"));
        // A disk of macOS does not tell these two apart.
        for network in [root.join("net"), root.join("Net")] {
            assert!(real(&path, &[network]).is_err(), "{name}");
        }
    }
    // Nor these letters from `s` and `st`.
    for system in ["System", "\u{17f}y\u{17f}tem", "SY\u{fb06}EM"] {
        let path = format!("/{system}/Volumes/Data/net/example.invalid");
        assert!(real(path.as_ref(), &UNCLEAR).is_err(), "{path}");
    }
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn nobody_can_tell_where_a_link_of_a_process_leads() -> TestResult {
    let own = format!("/proc/{}/root/etc/hosts", std::process::id());
    for path in [own.as_str(), "/proc/self/environ"] {
        assert!(real(path.as_ref(), &UNCLEAR).is_err(), "{path}");
    }
    let plain = "/proc/cpuinfo";
    assert_eq!(real(plain.as_ref(), &UNCLEAR)?.to_str(), Some(plain));
    Ok(())
}

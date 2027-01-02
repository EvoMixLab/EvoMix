use std::fs;
use std::os::unix::fs::symlink;

use super::real;

type TestResult = Result<(), Box<dyn std::error::Error + Send + Sync>>;

/// Otherwise an agent could send a request to another computer before the person has answered.
#[test]
fn nothing_below_the_network_folder_is_looked_up() -> TestResult {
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
    Ok(())
}

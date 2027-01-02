//! Paths that EvoMix does not look at. Looking at them can reach another computer, or they do not say
//! which file they are, so the request is refused, and the reason says why.

use std::os::unix::fs::symlink;

use super::{TestResult, temp_folder};
use crate::disk::lead::Session;

#[test]
fn a_path_below_net_is_not_looked_at() -> TestResult {
    let (_dir, folder) = temp_folder()?;
    let declined = Session::new(&folder)?.locate("/net/host/a.txt");
    assert!(declined.is_err_and(|reason| reason.contains("another computer")));
    Ok(())
}

#[test]
fn a_link_into_net_is_not_looked_at() -> TestResult {
    let (_dir, folder) = temp_folder()?;
    symlink("/net/host/share", folder.join("share"))?;
    let declined = Session::new(&folder)?.locate("share/a.txt");
    assert!(declined.is_err_and(|reason| reason.contains("another computer")));
    Ok(())
}

#[test]
fn names_that_do_not_say_which_file_they_are_are_not_looked_at() -> TestResult {
    let (_dir, folder) = temp_folder()?;
    let session = Session::new(&folder)?;
    for path in ["/.vol/16777221/4242", "/proc/self/fd/0", "/dev/fd/0"] {
        let declined = session.locate(path);
        assert!(
            declined.is_err_and(|reason| reason.contains("which file it is")),
            "{path}"
        );
    }
    Ok(())
}

#[test]
fn a_path_with_a_blank_at_one_end_is_not_looked_at() -> TestResult {
    let (_dir, folder) = temp_folder()?;
    let session = Session::new(&folder)?;
    for path in [" a.txt", "a.txt "] {
        let declined = session.locate(path);
        assert!(
            declined.is_err_and(|reason| reason.contains("blank")),
            "{path:?}"
        );
    }
    Ok(())
}

#[test]
fn links_that_lead_in_a_circle_are_declined() -> TestResult {
    let (_dir, folder) = temp_folder()?;
    symlink(folder.join("b"), folder.join("a"))?;
    symlink(folder.join("a"), folder.join("b"))?;
    let declined = Session::new(&folder)?.locate("a");
    assert!(declined.is_err_and(|reason| reason.contains("circle")));
    Ok(())
}

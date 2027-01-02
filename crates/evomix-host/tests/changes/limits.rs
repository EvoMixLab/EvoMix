//! What a snapshot leaves out, and how it says so.

use std::fs;

use evomix_host::changes::SnapshotGap;

use crate::TestResult;
use crate::support::{Lab, allow, expected, snapshot_of, taken, taken_with_gaps, write};

const NOT_YET: &str = "EvoMix does not look into them yet";

fn unreadable(names: &[&str]) -> [SnapshotGap; 1] {
    let names = names.iter().map(|name| (*name).to_owned()).collect();
    [SnapshotGap::Unreadable { names }]
}

#[tokio::test]
async fn a_repository_inside_is_a_gap() -> TestResult {
    let lab = Lab::new()?;
    let shop = lab.repository("shop")?;
    fs::create_dir(shop.join("deep er"))?;
    for inner in ["inner", "deep er/inner"] {
        fs::rename(lab.repository("other")?, shop.join(inner))?;
    }
    let store = lab.store(&shop).await?;

    let (found, gaps) = taken_with_gaps(&lab, &store).await?;

    assert_eq!(found, expected(&[("file.txt", "one\n")]));
    let names = ["deep er/inner", "inner"].map(ToOwned::to_owned).to_vec();
    let reason = NOT_YET.to_owned();
    assert_eq!(gaps, [SnapshotGap::Repositories { names, reason }]);
    Ok(())
}

/// Git names the repository only when the file is out of the index.
#[tokio::test]
async fn a_repository_in_the_place_of_a_file_is_a_gap() -> TestResult {
    let lab = Lab::new()?;
    let shop = lab.repository("shop")?;
    write(&shop, &[("inner", "known")])?;
    lab.commit(&shop)?;
    let store = lab.store(&shop).await?;
    taken(&lab, &store).await?;
    fs::remove_file(shop.join("inner"))?;
    write(&shop, &[("inner/new.txt", "new")])?;
    lab.git(&shop.join("inner"), &["init", "--quiet"])?;

    let (found, gaps) = taken_with_gaps(&lab, &store).await?;

    assert_eq!(found, expected(&[("file.txt", "one\n")]));
    let (names, reason) = (vec!["inner".to_owned()], NOT_YET.to_owned());
    assert_eq!(gaps, [SnapshotGap::Repositories { names, reason }]);
    Ok(())
}

/// What the snapshot before has of a known one stays, so that it does not count as deleted.
#[tokio::test]
async fn an_unreadable_file_is_a_gap() -> TestResult {
    let lab = Lab::new()?;
    let shop = lab.repository("shop")?;
    write(&shop, &[("known.txt", "known"), ("other.txt", "one")])?;
    lab.commit(&shop)?;
    let store = lab.store(&shop).await?;
    let mut all = taken(&lab, &store).await?;
    write(
        &shop,
        &[
            ("known.txt", "changed"),
            ("new.txt", "new"),
            ("other.txt", "two"),
        ],
    )?;
    allow(&shop.join("known.txt"), 0)?;
    allow(&shop.join("new.txt"), 0)?;

    let (found, gaps) = taken_with_gaps(&lab, &store).await?;

    all.extend(expected(&[("other.txt", "two")]));
    assert_eq!(found, all);
    assert_eq!(gaps, unreadable(&["known.txt", "new.txt"]));

    allow(&shop.join("known.txt"), 0o644)?;
    allow(&shop.join("new.txt"), 0o644)?;
    all.extend(expected(&[("known.txt", "changed"), ("new.txt", "new")]));
    assert_eq!(taken(&lab, &store).await?, all);
    Ok(())
}

#[tokio::test]
async fn an_unreadable_folder_is_a_gap() -> TestResult {
    let lab = Lab::new()?;
    let shop = lab.repository("shop")?;
    write(&shop, &[("closed/known.txt", "known")])?;
    lab.commit(&shop)?;
    let store = lab.store(&shop).await?;
    let before = taken(&lab, &store).await?;
    write(&shop, &[("closed/new.txt", "new"), ("other.txt", "other")])?;
    for (mode, names) in [
        (0, ["closed/", "closed/known.txt"]),
        // Its names can be seen, and nothing else.
        (0o444, ["closed/known.txt", "closed/new.txt"]),
    ] {
        allow(&shop.join("closed"), mode)?;
        let found = taken_with_gaps(&lab, &store).await;
        allow(&shop.join("closed"), 0o755)?;

        let (found, gaps) = found?;
        assert_eq!(gaps, unreadable(&names), "{mode:o}");
        let mut all = before.clone();
        all.insert("other.txt".to_owned(), "other".to_owned());
        assert_eq!(found, all, "{mode:o}");
    }
    assert_eq!(taken(&lab, &store).await?["closed/new.txt"], "new");
    Ok(())
}

/// Git prints the name as it is.
#[tokio::test]
async fn an_unreadable_folder_can_have_any_name() -> TestResult {
    let lab = Lab::new()?;
    let shop = lab.repository("shop")?;
    let names = ["a: b", "line\nbreak", "quote's"];
    for name in names {
        write(&shop, &[(&format!("{name}/known.txt"), "known")])?;
    }
    lab.commit(&shop)?;
    let store = lab.store(&shop).await?;
    let before = taken(&lab, &store).await?;
    for name in names {
        allow(&shop.join(name), 0)?;
    }

    let found = taken_with_gaps(&lab, &store).await;

    for name in names {
        allow(&shop.join(name), 0o755)?;
    }
    let all = names.map(|name| [format!("{name}/"), format!("{name}/known.txt")]);
    let names = all.into_iter().flatten().collect();
    assert_eq!(found?, (before, vec![SnapshotGap::Unreadable { names }]));
    Ok(())
}

#[tokio::test]
async fn an_error_names_the_file() -> TestResult {
    let lab = Lab::new()?;
    let shop = lab.repository("shop")?;
    write(&shop, &[(".git/info/attributes", "*.txt text\n")])?;
    let store = lab.store(&shop).await?;
    for name in [".git/index", ".git/info/attributes"] {
        let file = shop.join(name);
        allow(&file, 0)?;

        let error = snapshot_of(&store).await.err().ok_or("no error")?;

        allow(&file, 0o644)?;
        let reason = "Permission denied (os error 13)";
        assert_eq!(error.to_string(), format!("{}: {reason}", file.display()));
    }
    Ok(())
}

/// An agent could hide a file behind a name like that, because Git takes it for its own.
#[tokio::test]
async fn a_name_that_git_refuses_is_a_gap() -> TestResult {
    let lab = Lab::new()?;
    let shop = lab.repository("shop")?;
    let (hidden, short) = (".g\u{200c}it", "git~1/config");
    write(
        &shop,
        &[("new.txt", "new"), (hidden, "hidden"), (short, "hidden")],
    )?;
    let store = lab.store(&shop).await?;

    let (found, gaps) = taken_with_gaps(&lab, &store).await?;

    assert_eq!(
        found,
        expected(&[("file.txt", "one\n"), ("new.txt", "new")])
    );
    assert_eq!(gaps, unreadable(&[hidden, short]));
    Ok(())
}

/// A repository can have such a file if the person's Git allows it. Ours cannot take it out either.
#[tokio::test]
async fn a_file_that_git_cannot_take_out_is_a_gap() -> TestResult {
    let lab = Lab::new()?;
    let shop = lab.repository("shop")?;
    write(&shop, &[("git~1/config", "known")])?;
    let adds = ["-c", "core.protectNTFS=false", "add", "--all"];
    lab.git(&shop, &adds)?;
    let store = lab.store(&shop).await?;
    let all = expected(&[("file.txt", "one\n"), ("git~1/config", "known")]);
    assert_eq!(taken(&lab, &store).await?, all);
    fs::remove_dir_all(shop.join("git~1"))?;

    let (found, gaps) = taken_with_gaps(&lab, &store).await?;

    assert_eq!((found, gaps), (all, unreadable(&["git~1/config"]).to_vec()));
    Ok(())
}

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use evomix_host::Environment;
use evomix_host::changes::{Git, GitError, Root, Settings, repository_in};
use tokio::process::Command;

use crate::TestResult;
use crate::support::Lab;

/// The settings that reach a command of Git for this folder.
async fn passed_on(git: &Git, folder: &Path) -> TestResult<BTreeMap<String, String>> {
    let settings = Settings::read(git, &root(folder).await?).await?;
    let mut command = Command::new("git");
    settings.apply(&mut command);
    let arguments: Vec<_> = command.as_std().get_args().collect();
    let mut options = BTreeMap::new();
    for pair in arguments.chunks(2) {
        let [flag, option] = pair else {
            return Err(format!("{arguments:?}").into());
        };
        assert_eq!(*flag, "-c");
        let option = option.to_str().ok_or("no text")?;
        let (name, value) = option.split_once('=').ok_or("no value")?;
        let twice = options.insert(name.to_owned(), value.to_owned());
        assert_eq!(twice, None, "{name}");
    }
    Ok(options)
}

async fn root(folder: &Path) -> TestResult<Root> {
    Ok(Root {
        folder: folder.to_owned(),
        git: repository_in(folder).await?,
    })
}

/// The `git` of somebody with this home folder.
async fn git(variables: &[(&str, &Path)]) -> TestResult<Git> {
    let path = std::env::var_os("PATH")
        .map(PathBuf::from)
        .unwrap_or_default();
    let variables = variables.iter().copied().chain([("PATH", path.as_path())]);
    Ok(Git::find(variables.collect::<Environment>()).await?)
}

fn map(options: &[(&str, &str)]) -> BTreeMap<String, String> {
    let owned = |(name, value): &(&str, &str)| ((*name).to_owned(), (*value).to_owned());
    options.iter().map(owned).collect()
}

/// What Git does without any setting, on every disk.
const DEFAULTS: [(&str, &str); 4] = [
    ("core.ignoreCase", "false"),
    ("core.precomposeUnicode", "false"),
    ("core.sparseCheckout", "false"),
    ("core.symlinks", "true"),
];

#[tokio::test]
async fn passes_on_what_decides_how_files_are_read() -> TestResult {
    let lab = Lab::new()?;
    let shop = lab.repository("shop")?;
    fs::write(
        lab.home.join(".gitconfig"),
        "[core]
            autocrlf = input
            eol = lf
            excludesFile = ~/my ignored=names
            attributesFile = /etc/attributes
            symlinks
        ",
    )?;
    fs::write(
        shop.join(".git/config"),
        "[core]
            repositoryformatversion = 0
            AUTOCRLF = true
            ignoreCase = true
            ignoreCase = false
            precomposeUnicode = true
            symlinks = false
            sparseCheckout = true
            sparseCheckoutCone = false
        ",
    )?;
    let git = git(&[("HOME", &lab.home)]).await?;

    let ignored = lab.home.join("my ignored=names").display().to_string();
    assert_eq!(
        passed_on(&git, &shop).await?,
        map(&[
            ("core.autocrlf", "true"),
            ("core.eol", "lf"),
            ("core.ignoreCase", "false"),
            ("core.precomposeUnicode", "true"),
            ("core.symlinks", "false"),
            ("core.sparseCheckout", "true"),
            ("core.sparseCheckoutCone", "false"),
            ("core.excludesFile", &ignored),
            ("core.attributesFile", "/etc/attributes"),
        ])
    );
    Ok(())
}

#[tokio::test]
async fn passes_on_nothing_else() -> TestResult {
    let lab = Lab::new()?;
    let shop = lab.repository("shop")?;
    for (name, value) in [
        ("core.fsmonitor", "program"),
        ("core.hooksPath", "hooks"),
        ("core.worktree", "/another"),
        ("core.trustctime", "false"),
        ("core.checkStat", "minimal"),
        ("core.ignoreStat", "true"),
        ("core.fileMode", "false"),
        ("core.symlinks", "true"),
        ("core.ignoreCase", "false"),
        ("core.precomposeUnicode", "false"),
        ("filter.x.clean", "program"),
        ("diff.external", "program"),
        ("alias.x", "!program"),
    ] {
        lab.git(&shop, &["config", name, value])?;
    }
    let git = git(&[]).await?;

    assert_eq!(passed_on(&git, &shop).await?, map(&DEFAULTS));

    // What the person's own Git leaves out has to be known all the same.
    let settings = Settings::read(&git, &root(&shop).await?).await?;
    assert!(!settings.file_mode);
    lab.git(&shop, &["config", "core.fileMode", "true"])?;
    let settings = Settings::read(&git, &root(&shop).await?).await?;
    assert!(settings.file_mode);
    Ok(())
}

#[tokio::test]
async fn the_default_file_of_ignored_names_counts() -> TestResult {
    let lab = Lab::new()?;
    let shop = lab.repository("shop")?;
    let elsewhere = lab.home.join("settings");
    for (variables, folder) in [
        (vec![("HOME", lab.home.as_path())], lab.home.join(".config")),
        (
            vec![("HOME", &lab.home), ("XDG_CONFIG_HOME", Path::new(""))],
            lab.home.join(".config"),
        ),
        (
            vec![("HOME", &lab.home), ("XDG_CONFIG_HOME", &elsewhere)],
            elsewhere.clone(),
        ),
    ] {
        let options = passed_on(&git(&variables).await?, &shop).await?;

        let file = |name: &str| folder.join("git").join(name).display().to_string();
        assert_eq!(options["core.excludesFile"], file("ignore"));
        assert_eq!(options["core.attributesFile"], file("attributes"));
    }
    Ok(())
}

#[tokio::test]
async fn a_repository_around_a_folder_has_no_say() -> TestResult {
    let lab = Lab::new()?;
    lab.repository("people/me")?;
    lab.git(&lab.home, &["config", "core.autocrlf", "true"])?;
    let notes = lab.home.join("notes");
    fs::create_dir(&notes)?;

    let options = passed_on(&git(&[("HOME", &lab.home)]).await?, &notes).await?;

    assert_eq!(options.get("core.autocrlf"), None);
    Ok(())
}

/// Without a repository nobody has asked the disk yet, which `git init` does.
#[tokio::test]
async fn a_folder_without_a_repository_is_read_as_after_git_init() -> TestResult {
    let lab = Lab::new()?;
    let notes = lab.place.join("Notes");
    fs::create_dir(&notes)?;
    let git = git(&[("HOME", &lab.home)]).await?;
    assert!(
        passed_on(&git, &notes)
            .await?
            .contains_key("core.ignoreCase")
    );
    fs::write(notes.join("Read me.txt"), "")?;
    let before = passed_on(&git, &notes).await?;

    lab.git(&notes, &["init", "--quiet"])?;

    assert_eq!(passed_on(&git, &notes).await?, before);
    Ok(())
}

#[tokio::test]
async fn knows_the_format_of_the_contents() -> TestResult {
    let lab = Lab::new()?;
    let git = git(&[("HOME", &lab.home)]).await?;
    for (format, sha256) in [("sha1", false), ("sha256", true)] {
        let shop = lab.place.join(format);
        fs::create_dir(&shop)?;
        let option = format!("--object-format={format}");
        lab.git(&shop, &["init", "--quiet", &option])?;

        let settings = Settings::read(&git, &root(&shop).await?).await?;

        assert_eq!(settings.sha256, sha256);
    }
    Ok(())
}

#[tokio::test]
async fn a_repository_that_git_cannot_read_is_an_error() -> TestResult {
    let lab = Lab::new()?;
    let shop = lab.repository("shop")?;
    let git = git(&[("HOME", &lab.home)]).await?;
    for (config, words) in [
        ("[core]\nrepositoryformatversion = 99\n", "found 99"),
        (
            "[core]\nrepositoryformatversion = 1\n[extensions]\nstrange = 1\n",
            "strange",
        ),
        ("[core\n", "bad config line 1"),
    ] {
        fs::write(shop.join(".git/config"), config)?;

        let error = Settings::read(&git, &root(&shop).await?).await.err();

        let Some(GitError::Failed { command, reason }) = error else {
            return Err(format!("{config}: {error:?}").into());
        };
        assert_eq!(command, "config");
        assert!(reason.contains(words), "{reason}");
    }

    // An old one that says nothing about its format is fine.
    fs::write(shop.join(".git/config"), "[core]\nautocrlf = true\n")?;
    let options = passed_on(&git, &shop).await?;
    assert_eq!(options["core.autocrlf"], "true");
    Ok(())
}

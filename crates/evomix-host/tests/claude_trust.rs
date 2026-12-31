//! The entry in Claude Code's own file that says that a person trusts a folder.

use std::fs;
use std::io::Read as _;
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::Command;

use evomix_host::{ClaudeTrust, Environment, trust_in_claude_code};
use serde_json::{Value, json};
use tempfile::TempDir;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

/// Written by hand, so its order and its spaces are not the ones that a program would choose.
const CONFIG: &str = r#"{
  "zeta": 12345678901234567890123, "numStartups":  7,
  "projects": {
    "/code/größe": { "hasTrustDialogAccepted": false , "history": ["a\u00e9", 1.50] },
    "/code/shop": {"allowedTools": [ ], "hasTrustDialogAccepted": true},
    "/code/empty": { }
  },
  "alpha": null
}
"#;

/// A home folder with Claude Code's file in it.
struct Home {
    folder: TempDir,
}

impl Home {
    fn with(config: &str) -> TestResult<Self> {
        let home = Self {
            folder: tempfile::tempdir()?,
        };
        fs::write(home.config(), config)?;
        fs::set_permissions(home.config(), fs::Permissions::from_mode(0o600))?;
        Ok(home)
    }

    fn config(&self) -> PathBuf {
        self.folder.path().join(".claude.json")
    }

    fn environment(&self) -> Environment {
        [("HOME", self.folder.path())].into_iter().collect()
    }

    async fn trust(&self, folder: &str) -> TestResult<String> {
        let trust = trust_in_claude_code(&self.environment(), Path::new(folder)).await?;
        assert_eq!(trust, ClaudeTrust::Given, "{folder}");
        Ok(fs::read_to_string(self.config())?)
    }

    fn names(&self) -> TestResult<Vec<String>> {
        let entries = fs::read_dir(self.folder.path())?;
        let name = |entry: std::io::Result<fs::DirEntry>| {
            Ok(entry?.file_name().to_string_lossy().into_owned())
        };
        entries.map(name).collect()
    }
}

/// The way to this folder from the one that the tests run in.
fn relative(folder: &Path) -> TestResult<String> {
    let here = fs::canonicalize(".")?;
    let up = "../".repeat(here.components().count() - 1);
    let way = format!("{up}{}", folder.strip_prefix("/")?.display());
    assert!(fs::exists(&way)?, "{way}");
    Ok(way)
}

fn is_trusted(config: &str, folder: &str) -> TestResult<bool> {
    let config: Value = serde_json::from_str(config)?;
    Ok(config["projects"][folder]["hasTrustDialogAccepted"] == json!(true))
}

/// What has to be taken out of the new text, or put back, to get the old one.
fn difference<'a>(old: &'a str, new: &'a str) -> (&'a str, &'a str) {
    let same = |(left, right): &(u8, u8)| left == right;
    let start = old.bytes().zip(new.bytes()).take_while(same).count();
    let shorter = old.len().min(new.len()) - start;
    let from_end = old.bytes().rev().zip(new.bytes().rev());
    let end = from_end.take(shorter).take_while(same).count();
    (&old[start..old.len() - end], &new[start..new.len() - end])
}

#[tokio::test]
async fn a_new_folder_is_added_and_nothing_else_changes() -> TestResult {
    let home = Home::with(CONFIG)?;

    let config = home.trust("/code/new \"one\"").await?;

    assert!(is_trusted(&config, "/code/new \"one\"")?, "{config}");
    let (removed, added) = difference(CONFIG, &config);
    assert_eq!(removed, "", "only something new comes in: {config}");
    assert!(added.len() < 70, "and not more than the entry: {added}");
    assert_eq!(home.names()?, [".claude.json"], "no copy is left behind");
    Ok(())
}

#[tokio::test]
async fn a_folder_that_is_known_and_not_trusted_keeps_the_rest_of_its_entry() -> TestResult {
    for (folder, removed, added) in [
        ("/code/größe", "fals", "tru"),
        ("/code/empty", "", "\"hasTrustDialogAccepted\":true"),
    ] {
        let home = Home::with(CONFIG)?;

        let config = home.trust(folder).await?;

        assert!(is_trusted(&config, folder)?, "{config}");
        assert_eq!(difference(CONFIG, &config), (removed, added));
    }
    Ok(())
}

#[tokio::test]
async fn a_file_without_folders_gets_its_first_one() -> TestResult {
    for before in ["{}", "{ \"numStartups\": 1 }", "{\"projects\":{}}"] {
        let home = Home::with(before)?;

        let config = home.trust("/code/new").await?;

        assert!(is_trusted(&config, "/code/new")?, "{before} -> {config}");
        assert_eq!(difference(before, &config).0, "", "{before} -> {config}");
    }
    Ok(())
}

/// JavaScript takes the last one of two members with the same name.
#[tokio::test]
async fn the_last_of_two_entries_counts() -> TestResult {
    let twice = r#"{"projects":{"/a":{"hasTrustDialogAccepted":true},"/a":{"hasTrustDialogAccepted":false}}}"#;
    let home = Home::with(twice)?;

    let config = home.trust("/a").await?;

    assert_eq!(difference(twice, &config), ("fals", "tru"));
    assert!(config.ends_with(r#""/a":{"hasTrustDialogAccepted":true}}}"#));

    let twice = r#"{"projects":{"/a":{"hasTrustDialogAccepted":true}},"projects":{}}"#;
    let home = Home::with(twice)?;
    let config = home.trust("/a").await?;
    assert!(config.ends_with(r#""projects":{"/a":{"hasTrustDialogAccepted":true}}}"#));
    Ok(())
}

#[tokio::test]
async fn a_folder_that_is_trusted_already_leaves_the_file_alone() -> TestResult {
    let home = Home::with(CONFIG)?;
    let before = fs::metadata(home.config())?;

    let config = home.trust("/code/shop").await?;

    let after = fs::metadata(home.config())?;
    assert_eq!(config, CONFIG);
    assert_eq!(after.ino(), before.ino(), "the file was not replaced");
    assert_eq!(after.modified()?, before.modified()?);
    Ok(())
}

/// The same letter can be stored in two ways. Claude Code looks for the composed one.
#[tokio::test]
async fn a_name_with_an_accent_is_written_as_claude_code_looks_for_it() -> TestResult {
    let home = Home::with("{}")?;

    let config = home.trust("/code/Cafe\u{301}").await?;

    assert!(is_trusted(&config, "/code/Caf\u{e9}")?, "{config}");
    Ok(())
}

#[tokio::test]
async fn a_link_stays_a_link_and_the_permissions_stay() -> TestResult {
    let home = Home::with("{}")?;
    let elsewhere = tempfile::tempdir()?;
    let real = elsewhere.path().join("settings.json");
    fs::rename(home.config(), &real)?;
    fs::set_permissions(&real, fs::Permissions::from_mode(0o640))?;
    symlink(&real, home.config())?;

    let config = home.trust("/code/new").await?;

    assert!(is_trusted(&config, "/code/new")?);
    assert_eq!(fs::read_link(home.config())?, real);
    assert_eq!(fs::metadata(&real)?.mode() & 0o7777, 0o640);
    Ok(())
}

#[tokio::test]
async fn without_a_file_nothing_is_created() -> TestResult {
    let home = tempfile::tempdir()?;
    let environment: Environment = [("HOME", home.path())].into_iter().collect();

    let trust = trust_in_claude_code(&environment, Path::new("/code/new")).await?;

    assert_eq!(trust, ClaudeTrust::NotSetUp);
    assert_eq!(fs::read_dir(home.path())?.count(), 0);
    Ok(())
}

#[tokio::test]
async fn the_error_names_the_part_of_the_file_that_is_wrong() -> TestResult {
    for (config, part) in [
        ("[]", "the file is not an object"),
        ("{\n\"projects\": 3}", "\"projects\" is not an object"),
        (
            "{\"projects\": {\"/code/new\": 3}}",
            "the entry of this folder is not an object",
        ),
        ("{\n\"projects\": {", "line 2"),
    ] {
        let home = Home::with(config)?;
        let failed = trust_in_claude_code(&home.environment(), Path::new("/code/new")).await;
        let error = failed.err().ok_or("it was taken")?.to_string();
        assert!(error.contains(part), "{error}");
    }
    Ok(())
}

/// Reading a pipe waits for somebody who writes, and every later start would wait with it.
#[tokio::test]
async fn a_pipe_in_place_of_the_file_is_an_error() -> TestResult {
    let home = Home::with("{}")?;
    fs::remove_file(home.config())?;
    let made = Command::new("mkfifo").arg(home.config()).status()?;
    assert!(made.success());

    let failed = trust_in_claude_code(&home.environment(), Path::new("/code/new")).await;

    let error = failed.err().ok_or("it was taken")?.to_string();
    assert!(error.contains("not a file"), "{error}");
    Ok(())
}

#[tokio::test]
async fn a_file_that_cannot_be_changed_is_named_in_the_error() -> TestResult {
    let broken = ["{\"projects\": {", "", "[]", "{\"projects\": 3}"];
    for (config, mode) in broken
        .map(|config| (config, 0o600))
        .into_iter()
        .chain([("{}", 0o400)])
    {
        let home = Home::with(config)?;
        fs::set_permissions(home.config(), fs::Permissions::from_mode(mode))?;

        let failed = trust_in_claude_code(&home.environment(), Path::new("/code/new")).await;

        let error = failed
            .err()
            .ok_or_else(|| format!("{config:?} was taken"))?;
        assert_eq!(error.file, home.config());
        assert_eq!(
            fs::read_to_string(home.config())?,
            config,
            "it is as it was"
        );
        assert_eq!(home.names()?, [".claude.json"]);
    }
    Ok(())
}

#[tokio::test]
async fn the_folder_for_the_settings_of_claude_code_decides_which_file_it_is() -> TestResult {
    let (home, other) = (Home::with("{}")?, Home::with("{}")?);
    let with = |folder: &str| -> Environment {
        let home = home.folder.path().display().to_string();
        let variables = [("HOME", home), ("CLAUDE_CONFIG_DIR", folder.to_owned())];
        variables.into_iter().collect()
    };
    let chosen = fs::canonicalize(other.folder.path())?;
    let folder = Path::new("/code/new");

    let trust = trust_in_claude_code(&with(&relative(&chosen)?), folder).await?;

    assert_eq!(trust, ClaudeTrust::NotSetUp);
    assert_eq!(fs::read_to_string(other.config())?, "{}");

    let trust = trust_in_claude_code(&with(&chosen.display().to_string()), folder).await?;

    assert_eq!(trust, ClaudeTrust::Given);
    assert!(is_trusted(
        &fs::read_to_string(other.config())?,
        "/code/new"
    )?);
    assert_eq!(fs::read_to_string(home.config())?, "{}");

    let trust = trust_in_claude_code(&with(""), folder).await?;

    assert_eq!(trust, ClaudeTrust::Given);
    assert!(is_trusted(
        &fs::read_to_string(home.config())?,
        "/code/new"
    )?);
    Ok(())
}

/// Trust covers the folders inside, so this would be almost everything that the person has.
#[tokio::test]
async fn the_home_folder_and_the_ones_around_it_never_get_an_entry() -> TestResult {
    let home = Home::with("{}")?;
    let real = fs::canonicalize(home.folder.path())?;

    for folder in real.ancestors() {
        let trust = trust_in_claude_code(&home.environment(), folder).await?;

        assert_eq!(trust, ClaudeTrust::HomeFolder, "{folder:?}");
        assert_eq!(fs::read_to_string(home.config())?, "{}", "{folder:?}");
    }
    let inside = real.join("code");
    let config = home.trust(&inside.to_string_lossy()).await?;
    assert!(is_trusted(&config, &inside.to_string_lossy())?);
    Ok(())
}

/// macOS shows every folder of the person under two names, and neither is a link.
#[cfg(target_os = "macos")]
#[tokio::test]
async fn the_home_folder_is_known_under_its_other_name() -> TestResult {
    let home = Home::with("{}")?;
    let real = fs::canonicalize(home.folder.path())?;
    let other = Path::new("/System/Volumes/Data").join(real.strip_prefix("/")?);
    assert_eq!(fs::canonicalize(&other)?, other, "it is no link");

    for (home_folder, folders) in [(&real, &other), (&other, &real)] {
        let environment: Environment = [("HOME", home_folder)].into_iter().collect();
        // The first ones are inside the folder for temporary files, which both names have.
        for folder in folders.ancestors().take(3) {
            let trust = trust_in_claude_code(&environment, folder).await?;

            assert_eq!(fs::read_to_string(home.config())?, "{}", "{folder:?}");
            assert_eq!(trust, ClaudeTrust::HomeFolder, "{home_folder:?} {folder:?}");
        }
    }
    Ok(())
}

/// Only Linux lets a name be something else than text.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn a_home_folder_whose_name_is_no_text_is_still_known() -> TestResult {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    let around = tempfile::tempdir()?;
    let home = around.path().join(OsStr::from_bytes(b"home-\xff"));
    fs::create_dir(&home)?;
    let config = home.join(".claude.json");
    fs::write(&config, "{}")?;
    let environment: Environment = [("HOME", &home)].into_iter().collect();

    let trust = trust_in_claude_code(&environment, &fs::canonicalize(around.path())?).await?;
    assert_eq!(trust, ClaudeTrust::HomeFolder);
    let trust = trust_in_claude_code(&environment, Path::new("/code/new")).await?;
    assert_eq!(trust, ClaudeTrust::Given);

    assert!(is_trusted(&fs::read_to_string(&config)?, "/code/new")?);
    Ok(())
}

/// macOS keeps the spelling with which a folder was made, and opens it under both.
#[tokio::test]
async fn the_home_folder_is_known_in_both_spellings() -> TestResult {
    let around = tempfile::tempdir()?;
    let around = fs::canonicalize(around.path())?;
    let spellings = [around.join("Jose\u{301}"), around.join("Jos\u{e9}")];
    fs::create_dir(&spellings[0])?;
    let config = spellings[0].join(".claude.json");
    fs::write(&config, "{}")?;

    let environment: Environment = [("HOME", &spellings[0])].into_iter().collect();
    for folder in &spellings {
        let trust = trust_in_claude_code(&environment, folder).await?;

        assert_eq!(trust, ClaudeTrust::HomeFolder, "{folder:?}");
        assert_eq!(fs::read_to_string(&config)?, "{}", "{folder:?}");
    }
    Ok(())
}

#[tokio::test]
async fn a_link_to_the_home_folder_hides_it_from_nobody() -> TestResult {
    let home = Home::with("{}")?;
    let elsewhere = tempfile::tempdir()?;
    let link = elsewhere.path().join("home");
    symlink(home.folder.path(), &link)?;
    let environment: Environment = [("HOME", &link)].into_iter().collect();

    let folder = fs::canonicalize(home.folder.path())?;
    let trust = trust_in_claude_code(&environment, &folder).await?;

    assert_eq!(trust, ClaudeTrust::HomeFolder);
    assert_eq!(fs::read_to_string(home.config())?, "{}");
    Ok(())
}

/// Then nobody can tell whether the folder is the home folder or one around it.
#[tokio::test]
async fn without_a_known_home_folder_nothing_is_written() -> TestResult {
    let settings = Home::with("{}")?;
    let place = ("CLAUDE_CONFIG_DIR", settings.folder.path());
    let homes = [None, Some("/no/such/home"), Some("no/such/home"), Some(".")];
    for home in homes {
        let home = home.map(|home| ("HOME", Path::new(home)));
        let environment: Environment = home.into_iter().chain([place]).collect();
        for folder in ["/", "/code/new"] {
            let trust = trust_in_claude_code(&environment, Path::new(folder)).await?;

            assert_eq!(trust, ClaudeTrust::NotSetUp, "{home:?} {folder}");
            assert_eq!(fs::read_to_string(settings.config())?, "{}", "{home:?}");
        }
    }
    Ok(())
}

/// Claude Code can be reading the file in this moment.
#[tokio::test]
async fn whoever_has_the_file_open_still_reads_all_of_the_old_text() -> TestResult {
    let home = Home::with(CONFIG)?;
    let mut open = fs::File::open(home.config())?;

    home.trust("/code/new").await?;

    let mut text = String::new();
    open.read_to_string(&mut text)?;
    assert_eq!(text, CONFIG);
    Ok(())
}

#[tokio::test]
async fn sessions_that_start_at_the_same_time_all_get_their_entry() -> TestResult {
    let home = Home::with(CONFIG)?;
    let folders: Vec<String> = (0..24).map(|number| format!("/code/{number}")).collect();

    let trust = |folder: String, environment: Environment| async move {
        trust_in_claude_code(&environment, Path::new(&folder)).await
    };
    let started = folders.iter().cloned();
    let started: Vec<_> = started
        .map(|folder| tokio::spawn(trust(folder, home.environment())))
        .collect();
    for one in started {
        assert_eq!(one.await??, ClaudeTrust::Given);
    }

    let config = fs::read_to_string(home.config())?;
    for folder in &folders {
        assert!(is_trusted(&config, folder)?, "{folder}: {config}");
    }
    Ok(())
}

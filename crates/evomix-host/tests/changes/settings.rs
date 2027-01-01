use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

use evomix_host::Environment;
use evomix_host::changes::{Git, Root, Settings, repository_in};
use tokio::process::Command;

use crate::TestResult;
use crate::support::{Lab, program, with_path};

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

/// The `git` of somebody with this home folder, without the settings of this computer.
async fn git(variables: &[(&str, &Path)]) -> TestResult<Git> {
    let path = std::env::var_os("PATH")
        .map(PathBuf::from)
        .unwrap_or_default();
    let others = [
        ("PATH", path.as_path()),
        ("GIT_CONFIG_SYSTEM", Path::new("/dev/null")),
    ];
    let variables = variables.iter().copied().chain(others);
    let environment: Environment = variables.collect();
    Ok(Git::find(environment, Path::new("/var/empty")).await?)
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
            sparseCheckout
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
    Ok(())
}

/// What the person's own Git leaves out has to be known all the same.
#[tokio::test]
async fn knows_whether_git_sees_that_a_file_is_executable() -> TestResult {
    let lab = Lab::new()?;
    let shop = lab.repository("shop")?;
    let git = git(&[]).await?;
    for (value, is_on) in [
        ("false", false),
        ("No", false),
        ("off", false),
        ("0", false),
        ("", false),
        ("true", true),
        ("yes", true),
        ("1", true),
    ] {
        lab.git(&shop, &["config", "core.fileMode", value])?;
        let settings = Settings::read(&git, &root(&shop).await?).await?;
        assert_eq!(settings.file_mode, is_on, "{value:?}");
    }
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
async fn finds_the_home_folder_as_git_does() -> TestResult {
    let lab = Lab::new()?;
    let shop = lab.repository("shop")?;
    let git = git(&[("HOME", &lab.home)]).await?;
    let home = lab.home.display();
    for (value, path) in [
        ("~/mine", format!("{home}/mine")),
        ("~//mine", format!("{home}//mine")),
        // Git knows where this one is, also without `HOME`.
        ("~root/mine", "~root/mine".to_owned()),
        ("/mine", "/mine".to_owned()),
        // Since 2.52, Git does not mind if this one is missing. It never does for the names to ignore.
        (":(optional)~/mine", format!("{home}/mine")),
    ] {
        lab.git(&shop, &["config", "core.excludesFile", value])?;
        let options = passed_on(&git, &shop).await?;
        assert_eq!(options["core.excludesFile"], path, "{value}");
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

/// The second condition came with 2.56. Before that, it is never true.
#[tokio::test]
async fn settings_for_some_folders_count_as_in_git() -> TestResult {
    let lab = Lab::new()?;
    let shop = lab.repository("work/shop")?;
    // Git compares the path of the link and the one to which it leads.
    let linked = lab.repository("work/linked")?;
    let elsewhere = lab.place.join("linked.git");
    fs::rename(linked.join(".git"), &elsewhere)?;
    symlink(&elsewhere, linked.join(".git"))?;
    let of_the_person = lab.home.join(".gitconfig");
    fs::write(lab.home.join("for-some"), "[core]\neol = crlf\n")?;
    let git = git(&[("HOME", &lab.home)]).await?;
    for (condition, shop) in ["gitdir", "worktree"]
        .iter()
        .flat_map(|condition| [(*condition, &shop), (*condition, &linked)])
    {
        let place = lab.place.display();
        let settings = format!("[includeIf \"{condition}:{place}/work/\"]\npath = for-some\n");
        fs::write(&of_the_person, settings)?;
        let mut asked = lab.git_command(shop);
        asked.env("GIT_CONFIG_GLOBAL", &of_the_person);
        let answer = asked
            .args(["config", "--default=none", "core.eol"])
            .output()?;
        let of_git = String::from_utf8(answer.stdout)?;
        assert!(condition == "worktree" || of_git == "crlf\n", "{of_git:?}");

        let options = passed_on(&git, shop).await?;

        let passed_on = options.get("core.eol").map_or("none", String::as_str);
        let case = format!("{condition} {}", shop.display());
        assert_eq!(passed_on, of_git.trim_end(), "{case}");
    }
    Ok(())
}

/// Without a repository nobody has asked the disk yet, which `git init` does.
#[tokio::test]
async fn a_folder_without_a_repository_is_read_as_after_git_init() -> TestResult {
    let lab = Lab::new()?;
    let git = git(&[("HOME", &lab.home)]).await?;
    let of_the_person = lab.home.join(".gitconfig");
    // On a disk that tells capitals apart, these are two files.
    let both = lab.place.join("Both");
    fs::create_dir(&both)?;
    fs::write(both.join("notes"), "")?;
    fs::write(both.join("NOTES"), "")?;
    for (name, settings) in [
        ("Both", ""),
        ("Notes", ""),
        ("Notes/2026/12", ""),
        (
            "Other",
            "[core]\nignoreCase = false\nprecomposeUnicode = false\n",
        ),
    ] {
        fs::write(&of_the_person, settings)?;
        let notes = lab.place.join(name);
        fs::create_dir_all(&notes)?;
        let before = passed_on(&git, &notes).await?;

        let mut init = lab.git_command(&notes);
        init.env("GIT_CONFIG_GLOBAL", &of_the_person);
        assert!(init.args(["init", "--quiet"]).status()?.success());

        assert_eq!(passed_on(&git, &notes).await?, before, "{name}");
    }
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

    // Git goes by what the repository itself says, and not by what this includes.
    let of_the_person = lab.home.join(".gitconfig");
    fs::write(
        &of_the_person,
        "[core]\nbare = true\n[extensions]\nobjectFormat = sha256\n",
    )?;
    let shop = lab.place.join("sha1");
    let path = of_the_person.display().to_string();
    lab.git(&shop, &["config", "include.path", &path])?;
    let settings = Settings::read(&git, &root(&shop).await?).await?;
    assert!(!settings.sha256);
    Ok(())
}

/// One that a later version of Git has, for example.
#[tokio::test]
async fn an_unknown_format_is_an_error() -> TestResult {
    let lab = Lab::new()?;
    let shop = lab.repository("shop")?;
    let answers = r#"case "$*" in
        *--version) echo 'git version 9.0.0' ;;
        *--show-object-format*) printf 'sha512\nfalse\n' ;;
    esac"#;
    program(&lab.home, "git", answers)?;
    let git = Git::find(with_path([&lab.home])?, &shop).await?;

    let error = Settings::read(&git, &root(&shop).await?).await.err();

    let words = r#"git rev-parse failed: it printed "sha512\nfalse\n""#;
    assert_eq!(error.ok_or("it is unknown")?.to_string(), words);
    Ok(())
}

/// Some people keep a repository without files beside its worktrees.
#[tokio::test]
async fn a_repository_without_files_is_an_error() -> TestResult {
    let lab = Lab::new()?;
    let shop = lab.repository("shop")?;
    let trees = lab.place.join("trees");
    let all = trees.join(".all").display().to_string();
    lab.git(&shop, &["clone", "--quiet", "--bare", ".", &all])?;
    fs::write(trees.join(".git"), "gitdir: ./.all\n")?;
    lab.git(&trees, &["worktree", "add", "--quiet", "main"])?;
    let git = git(&[("HOME", &lab.home)]).await?;
    let for_this_one_alone: [&[&str]; 3] = [
        &["config", "extensions.worktreeConfig", "true"],
        &["config", "--worktree", "core.bare", "true"],
        &["config", "--local", "--unset", "core.bare"],
    ];
    for changes in [&[][..], &for_this_one_alone] {
        for change in changes {
            lab.git(&trees, change)?;
        }

        let error = Settings::read(&git, &root(&trees).await?).await.err();

        let error = error.ok_or("it has no files")?.to_string();
        let words = "git rev-parse failed: this repository is bare, so it has no files";
        assert_eq!(error, words);
        let worktree = passed_on(&git, &trees.join("main")).await?;
        assert_eq!(worktree["core.symlinks"], "true");
    }
    Ok(())
}

/// In a snapshot, all of them would be missing.
#[tokio::test]
async fn a_repository_with_its_files_elsewhere_is_an_error() -> TestResult {
    let lab = Lab::new()?;
    let (library, shop) = (lab.repository("library")?, lab.repository("shop")?);
    let other = lab.place.join("other ");
    fs::create_dir(&other)?;
    let git = git(&[("HOME", &lab.home)]).await?;
    let library = library.display().to_string();
    lab.git(&shop, &["submodule", "--quiet", "add", &library, "inner"])?;
    // The settings of a submodule name its own folder.
    let inner = shop.join("inner");
    assert!(!lab.git(&inner, &["config", "core.worktree"])?.is_empty());
    assert_eq!(passed_on(&git, &inner).await?["core.symlinks"], "true");

    lab.git(&shop, &["config", "core.worktree", "../../other "])?;
    let error = Settings::read(&git, &root(&shop).await?).await.err();

    let reason = format!("the files of this repository are in {}", other.display());
    let words = format!("git rev-parse failed: {reason}");
    assert_eq!(error.ok_or("they are elsewhere")?.to_string(), words);
    Ok(())
}

#[tokio::test]
async fn a_repository_that_git_cannot_read_is_an_error() -> TestResult {
    let lab = Lab::new()?;
    let shop = lab.repository("shop")?;
    fs::write(
        lab.home.join(".gitconfig"),
        "[core]\nrepositoryformatversion = 0\n",
    )?;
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
        let error = error.ok_or(config)?.to_string();
        assert!(error.starts_with("git rev-parse failed: "), "{error}");
        assert!(error.contains(words), "{error}");
    }

    // An old one that says nothing about its format is fine.
    fs::write(shop.join(".git/config"), "[core]\nautocrlf = true\n")?;
    let options = passed_on(&git, &shop).await?;
    assert_eq!(options["core.autocrlf"], "true");

    // The list of its settings would lack this one without a word.
    let root = root(&shop).await?;
    Lab::shell(&shop, "chmod 0 .git/objects")?;
    let error = Settings::read(&git, &root).await.err();
    Lab::shell(&shop, "chmod 755 .git/objects")?;
    let error = error.ok_or("it is closed")?.to_string();
    assert!(error.contains("not a git repository"), "{error}");
    Ok(())
}

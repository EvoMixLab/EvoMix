use std::collections::BTreeSet;
use std::time::Duration;
use std::{env, fs};

use rustix::process::{Pid, test_kill_process};
use tempfile::TempDir;
use tokio::time::{pause, sleep, timeout};

use super::*;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

/// Runs commands of a shell in a folder, without the settings of this computer. It gets no other variables,
/// because `GIT_DIR` would lead to the repository of whoever runs the tests in a hook or a rebase.
fn shell(folder: &Path, script: &str) -> TestResult {
    let mut shell = std::process::Command::new("/bin/sh");
    let path = env::var_os("PATH").unwrap_or_default();
    shell.env_clear().env("PATH", path).env("HOME", folder);
    shell.envs([
        ("GIT_CONFIG_NOSYSTEM", "1"),
        ("GIT_CONFIG_GLOBAL", "/dev/null"),
    ]);
    let done = shell.args(["-e", "-c", script]).current_dir(folder);
    let done = done.output()?;
    let errors = String::from_utf8_lossy(&done.stderr);
    assert!(done.status.success(), "{errors}");
    Ok(())
}

/// A `git` that does this for every command, and the folder in which it is. Another process writes it, as
/// in `tests/changes/support.rs`.
fn stand_in(script: &str) -> TestResult<(TempDir, Git)> {
    let folder = tempfile::tempdir()?;
    let path = folder.path().join("git");
    let writes = format!("cat > git << 'END'\n#!/bin/sh\n{script}\nEND\nchmod 755 git");
    shell(folder.path(), &writes)?;
    let environment = [
        ("HOME", "/home/person"),
        ("XDG_CONFIG_HOME", "/home/person/settings"),
        ("GIT_CONFIG_GLOBAL", "/home/person/git"),
        ("GIT_CONFIG_SYSTEM", "/home/all/git"),
        ("GIT_DIR", "/another"),
        ("GIT_INDEX_FILE", "/another/index"),
        ("GIT_EXTERNAL_DIFF", "program"),
        ("GIT_CONFIG_PARAMETERS", "'core.fsmonitor=program'"),
        ("LANG", "de_DE.UTF-8"),
    ];
    let git = Git {
        path,
        version: LOWEST,
        folders: "/usr/bin:/bin".into(),
        environment: environment.into_iter().collect(),
    };
    Ok((folder, git))
}

/// The variables that the program gets, without those that the shell adds.
async fn variables(command: Command) -> Result<BTreeSet<String>, GitError> {
    let printed = run("env", command, Vec::new()).await?.output;
    let text = String::from_utf8_lossy(&printed).into_owned();
    let added = |line: &&str| {
        !["PWD=", "SHLVL=", "_="]
            .iter()
            .any(|name| line.starts_with(name))
    };
    Ok(text.lines().filter(added).map(ToOwned::to_owned).collect())
}

fn expected(lines: &[&str]) -> BTreeSet<String> {
    lines.iter().map(|line| (*line).to_owned()).collect()
}

#[tokio::test]
async fn only_programs_outside_the_folder_count() -> TestResult {
    let folder = tempfile::tempdir()?;
    let inside = folder.path().display();
    let path = format!(":.:bin:{inside}:/usr/bin:{inside}/gone/../bin:/bin:{inside} 2");
    let environment = [("PATH", path)].into_iter().collect();

    let folders = find::outside(&environment, folder.path()).await?;

    assert_eq!(folders, *format!("/usr/bin:/bin:{inside} 2"));
    Ok(())
}

#[tokio::test]
async fn nothing_of_the_person_reaches_a_command() -> TestResult {
    let (folder, git) = stand_in("exec /usr/bin/env")?;

    assert_eq!(
        variables(git.command(folder.path(), None)).await?,
        expected(&[
            "PATH=/usr/bin:/bin",
            "HOME=/var/empty",
            "LC_ALL=C",
            "GIT_CONFIG_NOSYSTEM=1",
            "GIT_CONFIG_GLOBAL=/dev/null",
            "GIT_ATTR_NOSYSTEM=1",
            "GIT_NO_LAZY_FETCH=1",
            "GIT_ALLOW_PROTOCOL=",
            "GIT_TERMINAL_PROMPT=0",
            "GIT_OPTIONAL_LOCKS=0",
            "GIT_LITERAL_PATHSPECS=1",
        ])
    );
    Ok(())
}

#[tokio::test]
async fn only_the_places_of_the_settings_reach_reading() -> TestResult {
    let (folder, git) = stand_in("exec /usr/bin/env")?;

    let root = Root {
        folder: folder.path().to_owned(),
        git: None,
    };
    let command = git.reading(&root);
    assert_eq!(command.as_std().get_current_dir(), Some(Path::new("/")));
    assert_eq!(
        variables(command).await?,
        expected(&[
            "PATH=/usr/bin:/bin",
            "HOME=/home/person",
            "XDG_CONFIG_HOME=/home/person/settings",
            "GIT_CONFIG_GLOBAL=/home/person/git",
            "GIT_CONFIG_SYSTEM=/home/all/git",
            "LC_ALL=C",
            "GIT_NO_LAZY_FETCH=1",
            "GIT_ALLOW_PROTOCOL=",
            "GIT_TERMINAL_PROMPT=0",
            "GIT_OPTIONAL_LOCKS=0",
        ])
    );
    Ok(())
}

#[tokio::test]
async fn an_error_has_the_words_of_git() -> TestResult {
    let (folder, git) = stand_in("echo 'error: one' >&2; echo 'fatal: two' >&2; exit 128")?;
    let error = run("status", git.command(folder.path(), None), Vec::new()).await;
    let message = "git status failed: error: one\nfatal: two";
    assert_eq!(error.err().ok_or("it failed")?.to_string(), message);

    let (folder, git) = stand_in("exit 3")?;
    let error = run("status", git.command(folder.path(), None), Vec::new()).await;
    let message = "git status failed: exit status: 3";
    assert_eq!(error.err().ok_or("it failed")?.to_string(), message);

    let (folder, git) = stand_in("seq 100000 >&2; exit 1")?;
    let error = run("status", git.command(folder.path(), None), Vec::new()).await;
    let Err(GitError::Failed { reason, .. }) = error else {
        return Err("it failed".into());
    };
    assert!(reason.len() <= 4096 && reason.ends_with("99999\n100000"));
    Ok(())
}

#[tokio::test]
async fn a_long_input_and_a_long_output_do_not_wait_for_each_other() -> TestResult {
    let (folder, git) = stand_in("exec cat")?;
    let input: Vec<u8> = (0_u32..1_000_000).flat_map(u32::to_le_bytes).collect();

    let ended = run("cat", git.command(folder.path(), None), input.clone()).await?;

    assert!(ended.output == input);
    Ok(())
}

/// It leaves a program behind that prints into the same file.
#[tokio::test]
async fn nobody_else_changes_what_it_has_printed() -> TestResult {
    let (folder, git) = stand_in("seq 10000; seq 1000000 2000000 & sleep 0.01")?;

    let ended = run("list", git.command(folder.path(), None), Vec::new()).await?;

    let printed: String = (1..=10_000).map(|number| format!("{number}\n")).collect();
    assert!(ended.output.starts_with(printed.as_bytes()));
    Ok(())
}

/// On the disk, this file has only one byte.
#[tokio::test]
async fn an_output_without_an_end_does_not_fill_the_memory() -> TestResult {
    let (folder, git) = stand_in("dd if=/dev/zero bs=1 count=1 seek=300000000 2> /dev/null")?;

    let error = run("config", git.command(folder.path(), None), Vec::new()).await;

    let error = error.err().ok_or("it is too long")?.to_string();
    assert_eq!(error, "git config failed: it printed more than 300 MB");
    Ok(())
}

#[tokio::test]
async fn it_goes_with_everything_that_it_started() -> TestResult {
    let (folder, git) =
        stand_in("sleep 1000 & echo $$ $! > started.new; mv started.new started; wait")?;
    let list = folder.path().join("started");
    let mut command = git.command(folder.path(), None);
    command.current_dir(folder.path());
    let running = tokio::spawn(run("status", command, Vec::new()));
    let is_there = async {
        while !list.exists() {
            sleep(Duration::from_millis(10)).await;
        }
    };
    timeout(Duration::from_secs(10), is_there).await?;
    let started = fs::read_to_string(&list)?;
    let numbers: Vec<i32> = started
        .split_whitespace()
        .map(str::parse)
        .collect::<Result<_, _>>()?;
    assert_eq!(numbers.len(), 2);

    running.abort();

    let gone = async {
        for number in numbers.into_iter().filter_map(Pid::from_raw) {
            while test_kill_process(number).is_ok() {
                sleep(Duration::from_millis(10)).await;
            }
        }
    };
    timeout(Duration::from_secs(10), gone).await?;
    Ok(())
}

#[tokio::test]
async fn a_program_that_never_ends_takes_too_long() -> TestResult {
    let (folder, git) = stand_in("sleep 1000")?;
    let command = git.command(folder.path(), None);
    pause();

    let error = run("status", command, Vec::new()).await.err();
    assert_eq!(error, Some(GitError::TimedOut));

    // Before it is known to be Git, the error names it.
    let error = find::version_of(&git.path, &git.folders).await.err();
    let reason = format!("{}: it took too long", git.path.display());
    assert_eq!(error, Some(failed("--version", reason)));
    Ok(())
}

/// A repository that names a program as its monitor and as its filter, with a submodule that does so, too,
/// and that Git is to look into. Every file has changed but not its size, so Git has to read them.
/// `programs` also has a program with the name `false`.
const HOSTILE: &str = r#"
git() {
    command git -c user.name=Me -c user.email=me@example.com -c protocol.file.allow=always "$@"
}
mkdir programs
cat > programs/false << END
#!/bin/sh
echo "\$0" >> "$PWD/started"
exec cat
END
chmod 755 programs/false
for name in library shop; do
    git init --quiet $name
    echo '*.txt filter=program' > $name/.gitattributes
    echo one > $name/file.txt
    git -C $name add --all
    git -C $name commit --quiet --message work
done
git -C shop submodule --quiet add "$PWD/library" library
git -C shop config --file .gitmodules submodule.library.ignore none
git -C shop add .gitmodules
git -C shop commit --quiet --message library
mkdir -p store/refs store/objects/info
git -C shop rev-parse HEAD > store/HEAD
echo "$PWD/shop/.git/objects" > store/objects/info/alternates
cp shop/.git/index store/index
for name in shop shop/library; do
    git -C $name config filter.program.clean "$PWD/programs/false"
    git -C $name config core.fsmonitor "$PWD/programs/false"
    echo two > $name/file.txt
done
"#;

#[tokio::test]
async fn nothing_of_a_repository_is_started() -> TestResult {
    let lab = tempfile::tempdir()?;
    let place = fs::canonicalize(lab.path())?;
    shell(&place, HOSTILE)?;
    let mut folders = place.join("programs").into_os_string();
    folders.push(":");
    folders.push(env::var_os("PATH").unwrap_or_default());
    let environment = [("PATH", folders)].into_iter().collect();
    let git = Git::find(environment, &place.join("shop")).await?;
    let started = place.join("started");

    // Without this, Git would look into the submodule for the first four.
    let alone = "--ignore-submodules=all";
    for (arguments, printed) in [
        (&["status", "--short", "-uno", alone][..], " M file.txt\n"),
        (&["diff", "--name-only", alone], "file.txt\n"),
        (&["diff-files", "--name-only", alone], "file.txt\n"),
        (&["diff-index", "--name-only", alone, "HEAD"], "file.txt\n"),
        (&["ls-files", "--modified"], "file.txt\n"),
        (
            &["check-attr", "filter", "file.txt"],
            "file.txt: filter: program\n",
        ),
        (&["update-index", "file.txt"], ""),
        (&["cat-file", "blob", ":file.txt"], "two\n"),
    ] {
        let mut command = git.command(&place.join("store"), Some(&place.join("shop")));
        command.args(arguments);
        let output = run("test", command, Vec::new()).await?.output;
        assert_eq!(String::from_utf8(output)?, printed, "{arguments:?}");
        assert!(!started.exists(), "{arguments:?}");
    }

    // Without our options, it would start.
    shell(&place, "git -C shop status --short")?;
    assert!(started.exists());
    Ok(())
}

/// Two states of stored files. The second one says that all of them are binary, and so do the index and the
/// last commit of the store.
const STORED: &str = r#"
git() {
    command git --git-dir=store -c user.name=Me -c user.email=me@example.com "$@"
}
add() {
    content=$(printf "$2" | git hash-object -w --stdin)
    printf "100644 $content\t$1\n" | git update-index --index-info
}
command git init --quiet --bare store
add cart.ts 'one\ntwo\n'
git tag before $(git write-tree)
add cart.ts 'one\nthree\n'
add .gitattributes '* binary\n'
git tag after $(git write-tree)
commit=$(git commit-tree -m after after)
echo $commit > store/HEAD
"#;

/// Otherwise an agent could hide with one line what it has changed.
#[tokio::test]
async fn attributes_among_stored_files_do_not_count() -> TestResult {
    let lab = tempfile::tempdir()?;
    shell(lab.path(), STORED)?;
    let path = env::var_os("PATH").unwrap_or_default();
    let environment = [("PATH", path)].into_iter().collect();
    let git = Git::find(environment, lab.path()).await?;

    let mut command = git.command(&lab.path().join("store"), None);
    command.args(["diff-tree", "-r", "--numstat", "before", "after"]);
    let output = run("diff-tree", command, Vec::new()).await?.output;

    let lines = "1\t0\t.gitattributes\n1\t1\tcart.ts\n";
    assert_eq!(String::from_utf8(output)?, lines);
    Ok(())
}

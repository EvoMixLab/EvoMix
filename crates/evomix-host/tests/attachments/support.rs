use std::collections::BTreeSet;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use evomix_host::{Attachment, Host, Source};
use sqlx::sqlite::{SqliteConnectOptions, SqliteConnection};
use sqlx::{AssertSqlSafe, ConnectOptions, Connection};
use tempfile::TempDir;

use crate::TestResult;

/// The computer of one person, with a folder for EvoMix and one for the person's own files.
pub struct Computer {
    root: PathBuf,
    _folder: TempDir,
}

impl Computer {
    pub fn new() -> TestResult<Self> {
        let folder = tempfile::tempdir()?;
        // On macOS, the folder for temporary files is behind a symbolic link.
        let root = folder.path().canonicalize()?;
        fs::create_dir(root.join("data"))?;
        fs::create_dir(root.join("files"))?;
        Ok(Self {
            root,
            _folder: folder,
        })
    }

    pub async fn host(&self) -> TestResult<Host> {
        Ok(Host::open(&self.database(), Path::new("/bin/sh")).await?)
    }

    pub fn database(&self) -> PathBuf {
        self.root.join("data/sessions.db")
    }

    /// Where the person has a file with this name, or could have one.
    pub fn path(&self, name: impl AsRef<Path>) -> PathBuf {
        self.root.join("files").join(name)
    }

    pub fn file(&self, name: impl AsRef<Path>, content: &[u8]) -> TestResult<PathBuf> {
        let path = self.path(name);
        fs::write(&path, content)?;
        Ok(path)
    }

    pub fn attachments(&self) -> PathBuf {
        self.root.join("data/attachments")
    }

    /// Where the copy of this attachment is.
    pub fn copy(&self, attachment: &Attachment) -> TestResult<PathBuf> {
        let copy = attachment.copy.as_ref().ok_or("there is no copy")?;
        Ok(self.attachments().join(&attachment.id).join(&copy.file))
    }

    /// What is in the folder for attachments. The first copy creates it.
    pub fn kept(&self) -> TestResult<BTreeSet<String>> {
        if !self.attachments().exists() {
            return Ok(BTreeSet::new());
        }
        let entries = fs::read_dir(self.attachments())?;
        let name = |entry: fs::DirEntry| entry.file_name().to_string_lossy().into_owned();
        Ok(entries
            .map(|entry| entry.map(name))
            .collect::<Result<_, _>>()?)
    }

    /// The identifiers of all records.
    pub async fn records(&self) -> TestResult<BTreeSet<String>> {
        let mut connection = self.connect().await?;
        let ids = sqlx::query_scalar("SELECT id FROM attachment");
        let ids: Vec<String> = ids.fetch_all(&mut connection).await?;
        connection.close().await?;
        Ok(ids.into_iter().collect())
    }

    /// Changes the database behind the back of the host.
    pub async fn sql(&self, statements: String) -> TestResult {
        let mut connection = self.connect().await?;
        let statements = sqlx::raw_sql(AssertSqlSafe(statements));
        statements.execute(&mut connection).await?;
        Ok(connection.close().await?)
    }

    async fn connect(&self) -> sqlx::Result<SqliteConnection> {
        SqliteConnectOptions::new()
            .filename(self.database())
            .connect()
            .await
    }
}

/// The beginning of a PNG of this size.
pub fn png(width: u32, height: u32) -> Vec<u8> {
    let mut picture = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
    picture.extend(width.to_be_bytes());
    picture.extend(height.to_be_bytes());
    picture
}

/// The rights of a file or folder.
pub fn mode(path: &Path) -> TestResult<u32> {
    Ok(fs::metadata(path)?.permissions().mode() & 0o7777)
}

pub fn text(path: &Path) -> Option<String> {
    path.to_str().map(ToOwned::to_owned)
}

/// Adds a picture with this name, and returns the identifier of the attachment.
pub async fn added(computer: &Computer, host: &Host, name: &str) -> TestResult<String> {
    let path = computer.file(name, &png(3, 2))?;
    Ok(host.attach(Source::Path(path)).await?.id)
}

/// Stores a session, as if this attachment had been sent in it.
pub async fn sent(computer: &Computer, attachment: &str, session: &str) -> TestResult {
    let statements = format!(
        "INSERT INTO session (id, agent, folder, running) VALUES ('{session}', 'codex', x'2f', 0); \
         UPDATE attachment SET session = '{session}', sent = 1 WHERE id = '{attachment}';"
    );
    computer.sql(statements).await
}

/// Exactly these have a copy and a record.
pub async fn assert_left(computer: &Computer, ids: &[&String]) -> TestResult {
    let ids: BTreeSet<String> = ids.iter().map(ToString::to_string).collect();
    assert_eq!(computer.kept()?, ids);
    assert_eq!(computer.records().await?, ids);
    Ok(())
}

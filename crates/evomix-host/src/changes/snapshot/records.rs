use crate::changes::RepoPath;

/// What `update-index -z --index-info` reads.
pub(super) struct Records {
    pub text: Vec<u8>,
    /// Stands for no content.
    zeros: String,
}

impl Records {
    pub fn new(sha256: bool) -> Self {
        Self {
            text: Vec::new(),
            zeros: "0".repeat(if sha256 { 64 } else { 40 }),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    pub fn remove(&mut self, path: &RepoPath) {
        let entry = format!("0 {} 0\t", self.zeros);
        self.text.extend_from_slice(entry.as_bytes());
        self.text.extend_from_slice(path.as_bytes());
        self.text.push(0);
    }
}

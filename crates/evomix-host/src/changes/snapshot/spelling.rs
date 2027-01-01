use std::collections::HashMap;

use crate::changes::RepoPath;

/// How Git writes the folders that it knows. On a disk that ignores capitals, a folder can have another name.
pub(super) struct Spelling(HashMap<Vec<u8>, Vec<u8>>);

impl Spelling {
    /// Takes what `ls-files -z` prints. Of several names for one folder, the first one counts for Git.
    pub fn of(files: &[u8]) -> Self {
        let (mut folders, mut last) = (HashMap::new(), &b""[..]);
        for file in files.split(|byte| *byte == 0) {
            let around = ends(file).last().map_or(&b""[..], |end| &file[..end]);
            if around != last {
                last = around;
                for end in ends(file) {
                    let folder = &file[..end];
                    let small = folder.to_ascii_lowercase();
                    folders.entry(small).or_insert_with(|| folder.to_vec());
                }
            }
        }
        Self(folders)
    }

    /// The name that `git add` would give to a new file, if it is another one.
    pub fn known(&self, path: &RepoPath) -> Option<RepoPath> {
        let small = path.as_bytes().to_ascii_lowercase();
        let (mut name, mut begin) = (path.as_bytes().to_vec(), 0);
        for end in ends(&small) {
            if let Some(folder) = self.0.get(&small[..end]) {
                name[begin..end].copy_from_slice(&folder[begin..end]);
                begin = end + 1;
            }
        }
        RepoPath::new(name).filter(|name| name != path)
    }
}

/// Where the folders around a file end.
fn ends(file: &[u8]) -> impl Iterator<Item = usize> + '_ {
    let letters = file.iter().enumerate();
    letters.filter_map(|(at, letter)| (*letter == b'/').then_some(at))
}

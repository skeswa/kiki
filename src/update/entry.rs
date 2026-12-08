//! One path's content, from disk or from jj, in a form that can be
//! compared: what kind of thing it is, whether it may run as a program,
//! and a fingerprint of its bytes.
//!
//! The fingerprint is the one Git gives a file (a "blob id"), so a file on
//! disk can be compared with the one jj recorded without reading jj's copy
//! back. jj's Git storage names each file by that id, and `jj file list`
//! prints it. Git's id is the [SHA-1] of `blob <size>\0` and the bytes
//! ([Git objects]). A link's bytes are the path it points to.
//!
//! [SHA-1]: https://en.wikipedia.org/wiki/SHA-1
//! [Git objects]: https://git-scm.com/book/en/v2/Git-Internals-Git-Objects

use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};

/// What is at one path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Entry {
    /// Nothing.
    Missing,
    /// A plain file. `executable` is the "may be run as a program" setting.
    File { executable: bool, blob: String },
    /// A symbolic link, whose bytes are the path it points to.
    Link { blob: String },
    /// A folder on disk, or a folder or submodule in jj.
    Folder,
    /// A conflict that jj recorded, which has no one content.
    Conflict,
}

impl Entry {
    /// What is on disk at `path`. A link is read as a link, never
    /// followed.
    pub fn read(path: &Path) -> io::Result<Entry> {
        let meta = match std::fs::symlink_metadata(path) {
            Ok(meta) => meta,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Entry::Missing),
            // A parent that is a file, not a folder, also means nothing is
            // at this path.
            Err(error) if error.raw_os_error() == Some(libc::ENOTDIR) => {
                return Ok(Entry::Missing);
            }
            Err(error) => return Err(error),
        };
        let kind = meta.file_type();
        if kind.is_symlink() {
            let target = std::fs::read_link(path)?;
            return Ok(Entry::Link {
                blob: blob_id(target.as_os_str().as_encoded_bytes()),
            });
        }
        if kind.is_dir() {
            return Ok(Entry::Folder);
        }
        Ok(Entry::File {
            // jj counts a file as executable if anyone may run it.
            executable: meta.permissions().mode() & 0o111 != 0,
            blob: blob_id(&std::fs::read(path)?),
        })
    }

    /// The same as [`Entry::read`], with any error as a message.
    pub fn at(path: &Path) -> Result<Entry, String> {
        Entry::read(path).map_err(|error| format!("could not read {}: {error}", path.display()))
    }

    /// One line of `jj file list`: its `file_type`, `executable`, and
    /// `normal_value`, which is the blob id of a plain file or link.
    pub fn from_jj(kind: &str, executable: bool, value: &str) -> Entry {
        match kind {
            "file" => Entry::File {
                executable,
                blob: value.to_string(),
            },
            "symlink" => Entry::Link {
                blob: value.to_string(),
            },
            "conflict" => Entry::Conflict,
            _ => Entry::Folder,
        }
    }

    pub fn exists(&self) -> bool {
        !matches!(self, Entry::Missing)
    }
}

/// Git's id for a file with these bytes.
pub fn blob_id(bytes: &[u8]) -> String {
    let mut hasher = Sha1::new();
    hasher.update(format!("blob {}\0", bytes.len()).as_bytes());
    hasher.update(bytes);
    hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// The bytes at `path` as jj stores them: a file's content, or the path a
/// link points to. Nothing there reads as no bytes.
pub fn bytes(path: &Path) -> io::Result<Vec<u8>> {
    match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => Ok(std::fs::read_link(path)?
            .into_os_string()
            .into_encoded_bytes()),
        Ok(_) => std::fs::read(path),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(error) => Err(error),
    }
}

//! Two file-system tricks that macOS offers and that a base update uses to
//! move files without writing over any (provisional choice for issue #4):
//!
//! - [`Files::clone_folder`] copies a whole folder in one call with
//!   [`clonefile`]. On [APFS], Apple's disk format, the copy shares the
//!   original's bytes until one side changes. It is like two names for one
//!   book, which get their own pages only when someone writes in them. So
//!   it is fast even for a big folder.
//! - [`Files::exchange`] swaps two paths in one step with [`renamex_np`]
//!   and `RENAME_SWAP`. No program ever sees a moment where either path is
//!   missing or half written.
//!
//! The plan is in `journal/investigations/2026/2026-11-30-cascade-probe.md`.
//! These are calls to the operating system, not other programs. They sit
//! here so that a test can say "cloning is unavailable", which a real Mac
//! cannot show on demand (`docs/reference/book/14-testing.md#fakes`).
//!
//! [`clonefile`]: https://keith.github.io/xcode-man-pages/clonefile.2.html
//! [`renamex_np`]: https://keith.github.io/xcode-man-pages/rename.2.html
//! [APFS]: https://en.wikipedia.org/wiki/Apple_File_System

use std::ffi::CString;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

/// The file-system calls a base update needs.
pub trait Files: Send + Sync {
    /// Copies the folder `from` to `to`, which must not exist yet, in one
    /// call. Fails with [`io::ErrorKind::Unsupported`] when the disk cannot
    /// clone, or the two paths are on different disks.
    fn clone_folder(&self, from: &Path, to: &Path) -> io::Result<()>;

    /// Swaps `a` and `b` in one step. Both must exist.
    fn exchange(&self, a: &Path, b: &Path) -> io::Result<()>;

    /// Renames `from` to `to`, failing if `to` already exists, so nothing
    /// that appeared there meanwhile is written over.
    fn move_new(&self, from: &Path, to: &Path) -> io::Result<()>;
}

/// The real calls.
pub struct MacFiles;

impl Files for MacFiles {
    fn clone_folder(&self, from: &Path, to: &Path) -> io::Result<()> {
        let (from, to) = (c_path(from)?, c_path(to)?);
        // SAFETY: both are valid C strings that live until the call ends.
        if unsafe { libc::clonefile(from.as_ptr(), to.as_ptr(), 0) } == 0 {
            return Ok(());
        }
        let error = io::Error::last_os_error();
        // ENOTSUP: the disk cannot clone. EXDEV: the paths are on two disks.
        match error.raw_os_error() {
            Some(libc::ENOTSUP) | Some(libc::EXDEV) => Err(io::Error::new(
                io::ErrorKind::Unsupported,
                format!("this disk cannot clone a folder: {error}"),
            )),
            _ => Err(error),
        }
    }

    fn exchange(&self, a: &Path, b: &Path) -> io::Result<()> {
        rename_with(a, b, libc::RENAME_SWAP)
    }

    fn move_new(&self, from: &Path, to: &Path) -> io::Result<()> {
        rename_with(from, to, libc::RENAME_EXCL)
    }
}

fn rename_with(from: &Path, to: &Path, flags: libc::c_uint) -> io::Result<()> {
    let (from, to) = (c_path(from)?, c_path(to)?);
    // SAFETY: both are valid C strings that live until the call ends.
    if unsafe { libc::renamex_np(from.as_ptr(), to.as_ptr(), flags) } == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

fn c_path(path: &Path) -> io::Result<CString> {
    CString::new(path.as_os_str().as_bytes())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "a path holds a zero byte"))
}

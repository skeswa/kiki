//! Kiki's settings.
//!
//! The settings file is not read yet, so every setting has its default value.
//! The keys and defaults are in `docs/reference/book/11-configuration.md`.

use std::path::PathBuf;

use crate::failure::Failure;

/// The folder for kiki's database, locks, and generated files: the
/// `[paths] state_dir` setting, which defaults to `~/.local/share/kiki`.
///
/// It is found from the `HOME` environment variable, so each test can give
/// `kk` its own home folder.
pub fn state_dir() -> Result<PathBuf, Failure> {
    let home = std::env::var_os("HOME")
        .filter(|home| !home.is_empty())
        .ok_or_else(|| {
            Failure::failed(
                "no_home",
                "HOME is not set, so kiki cannot find its state folder",
            )
        })?;
    Ok(PathBuf::from(home).join(".local/share/kiki"))
}

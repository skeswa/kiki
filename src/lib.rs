//! kiki coordinates [jj](https://jj-vcs.github.io/jj/latest/) workspaces, Rex
//! terminals, and coding agents. The `kk` program is a thin layer over this
//! library.
//!
//! The reference book is the contract for what this code must do. Start at
//! `docs/reference/README.md`. The planned modules are listed in
//! `docs/reference/book/13-architecture/crates.md#modules`; only the ones that
//! have work to do exist so far.

pub mod cli;
pub mod config;
pub mod failure;
pub mod store;

//! kiki coordinates [jj](https://jj-vcs.github.io/jj/latest/) workspaces, Rex
//! terminals, and coding agents. The `kk` program is a thin layer over this
//! library.
//!
//! The reference book is the contract for what this code must do. Start at
//! `docs/reference/README.md`. The modules follow
//! `docs/reference/book/13-architecture/crates.md#modules`. Several are empty
//! until their part of the book is built.
//!
//! Only [`outside`] starts or connects to other programs.

pub mod arrive;
pub mod caller;
pub mod catchup;
pub mod chain;
pub mod cleanup;
pub mod cli;
pub mod config;
pub mod failure;
pub mod note;
pub mod operations;
pub mod outside;
pub mod store;
pub mod thread;
pub mod tui;
pub mod update;
pub mod watch;

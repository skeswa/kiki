//! Threads: create, close, reopen, restart, and repair. See
//! `docs/reference/book/03-threads.md`.
//!
//! Built so far: the dedicated Rex server ([`rex_server`]), launching an
//! agent once ([`launch`]), choosing its account ([`accounts`]), recording
//! what its hooks report ([`hooks`]), and finding unsaved files
//! ([`unsaved`]).
//! Creating, closing, and the rest come in later steps of Stage 1.

pub mod accounts;
pub mod hooks;
pub mod launch;
pub mod rex_server;
pub mod unsaved;

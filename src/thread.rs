//! Threads: create, close, reopen, restart, and repair. See
//! `docs/reference/book/03-threads.md`.
//!
//! Built so far: the dedicated Rex server ([`rex_server`]), launching an
//! agent once ([`launch`]), choosing its account ([`accounts`]), recording
//! what its hooks report ([`hooks`]), finding unsaved files ([`unsaved`]),
//! creating a root thread ([`create`]), working out how a thread stands
//! ([`view`]), which thread a command means ([`which`]), closing
//! ([`close`]), ending terminals ([`ending`]), reopening ([`reopen`]),
//! restarting an agent ([`restart`]), repair ([`repair`]), asking an
//! agent to finish its work at the end of a turn ([`ask`]), giving an
//! agent a new message ([`prompt`]), and waiting for threads to reach a
//! state ([`wait`]), and trusting a harness's hooks ([`trust`]).

pub mod accounts;
pub mod approve;
pub mod ask;
pub mod close;
pub mod create;
pub mod detach;
pub mod done;
pub mod done_request;
pub mod ending;
pub mod hooks;
pub mod launch;
pub mod prompt;
pub mod reopen;
pub mod repair;
pub mod restart;
pub mod rex_server;
pub mod select;
pub mod set;
pub mod subagents;
pub mod sync;
pub mod trust;
pub mod undone;
pub mod unsaved;
pub mod view;
pub mod wait;
pub mod which;

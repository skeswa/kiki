//! The fast test suite, as one test program.
//!
//! Cargo runs test programs one after another, and a program ends only when
//! its slowest test does. So with many programs, most threads sat idle
//! while one slow test finished. In one program, all tests share one pool
//! of threads, and the suite links once. See
//! `docs/reference/book/14-testing.md#speed-rules`.
//!
//! Each module below was its own test program before. A module's tests are
//! named after it, such as `ls::many_first_runs_at_once_all_succeed`.

mod support;

mod accounts;
mod adapters;
mod authority;
mod bases;
mod catchup;
mod chain;
mod commands;
mod config;
mod done;
mod events;
mod fakes;
mod finishing;
mod handoff;
mod helpers;
mod hook;
mod journal;
mod landing;
mod launch;
mod lifecycle;
mod ls;
mod moments;
mod new;
mod notes;
mod onto_trunk;
mod recovery;
mod repo;
mod rex_server;
mod schema;
mod switch;
mod tui;
mod unsaved;
mod update;
mod wakes;
mod watch;

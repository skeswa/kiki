//! Reads `kk`'s arguments, runs the command, and prints the result.
//!
//! The rules for output and exit codes are in
//! `docs/reference/book/09-commands.md#output-for-scripts`.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{CommandFactory, FromArgMatches, Parser, Subcommand};
use serde_json::json;

use crate::catchup::{self, Scope, catch_up};
use crate::config;
use crate::failure::Failure;
use crate::operations::Context;
use crate::outside::Outside;
use crate::store::Store;

mod account;
pub(crate) mod attention;
pub(crate) mod confirm;
pub(crate) mod events;
mod finish;
pub(crate) mod lifecycle;
mod repo;
mod settings;
pub(crate) mod switch;
pub(crate) mod threads;
pub(crate) mod wait;
mod watch;

#[derive(Parser)]
#[command(
    name = "kk",
    version,
    about = "Coordinate jj workspaces, Rex terminals, and coding agents"
)]
struct Cli {
    /// Print one JSON object on standard output, for scripts.
    #[arg(long, global = true)]
    json: bool,

    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Make a thread and start its agent.
    New {
        /// The thread's name, which is also its bookmark's. Without one,
        /// kiki picks `unnamed-` and four letters.
        name: Option<String>,
        /// The agent's first prompt.
        #[arg(short = 'm', long = "message")]
        message: Option<String>,
        /// What the thread sits on: `trunk`, or a thread's name or id. The
        /// default is the current thread, or trunk when there is none.
        #[arg(long)]
        base: Option<String>,
        /// Keep the thread from cleanup.
        #[arg(long)]
        pin: bool,
        /// `claude-code` or `codex`.
        #[arg(long)]
        harness: Option<String>,
        /// The account to run the agent under.
        #[arg(long)]
        account: Option<String>,
        /// `autonomous` or `guarded`.
        #[arg(long)]
        mode: Option<String>,
        /// `ask`, `reviewed`, or `unchecked`.
        #[arg(long)]
        permissions: Option<String>,
        /// Start the agent even when the live-agent cap is reached.
        #[arg(long)]
        over_limit: bool,
    },

    /// List threads as a tree, each child under its parent.
    Ls {
        /// Add closed threads.
        #[arg(long)]
        all: bool,
        /// List every repo, from anywhere.
        #[arg(long)]
        all_repos: bool,
    },

    /// Show one thread in detail, with its revisions, or the repo when no
    /// thread is meant.
    Status {
        /// A thread's name or id. The default is the current thread.
        thread: Option<String>,
    },

    /// Print kiki's events, oldest first.
    Events {
        /// Only the events of these threads: names or ids, `cart::`,
        /// `children`, or a state word. The default is the whole repo.
        threads: Vec<String>,
        /// Only events after this `seq` number.
        #[arg(long)]
        since: Option<i64>,
        /// Keep printing new events as they happen.
        #[arg(long)]
        follow: bool,
    },

    /// Finish the working revision: commit it with a description and move
    /// the thread's bookmark to it.
    Done {
        /// What the revision does, and why.
        #[arg(short = 'm', long = "message")]
        message: String,
        /// A thread's name or id. The default is the current thread.
        thread: Option<String>,
    },

    /// Bring the thread up to date with its base now.
    Sync {
        /// A thread's name or id. The default is the current thread.
        thread: Option<String>,
    },

    /// Wait until threads reach a state, such as `finished` or `ready`.
    Wait {
        /// Thread selectors: names or ids, `cart::` for cart and all below
        /// it, `children`, or a state word. The default is the current
        /// thread. `kk wait children` without --for waits until each
        /// child's agent is finished, blocked, or stopped.
        threads: Vec<String>,
        /// A state from kk status, such as finished, blocked, conflicted,
        /// proposed, ready, or arrived.
        #[arg(long = "for", value_name = "STATE")]
        state: Option<String>,
        /// Give up after this long, such as 90s, 10m, or 1h, with exit
        /// code 6. Without it there is no limit.
        #[arg(long)]
        timeout: Option<String>,
    },

    /// Give an agent a new message, as a turn of its own.
    Prompt {
        /// Whom to tell: names or ids, `cart::`, `children`, or a state
        /// word.
        #[arg(required = true)]
        threads: Vec<String>,
        /// The message.
        #[arg(short = 'm', long = "message")]
        message: String,
    },

    /// Change a thread's mode, permission setting, pin, or base. Owner
    /// only.
    Set {
        /// A thread's name or id.
        thread: String,
        /// `autonomous` or `guarded`. It counts from the next command.
        #[arg(long)]
        mode: Option<String>,
        /// `ask`, `reviewed`, or `unchecked`. It counts from the next time
        /// the harness starts, such as after `kk resume`.
        #[arg(long)]
        permissions: Option<String>,
        /// Make it a pinned thread, which gets no updates from trunk.
        #[arg(long, conflicts_with = "no_pin")]
        pin: bool,
        /// Let it follow trunk again.
        #[arg(long)]
        no_pin: bool,
        /// `trunk`: make a child stop following its parent. Its base
        /// becomes the trunk commit beneath it, and it keeps all its
        /// revisions.
        #[arg(long, conflicts_with_all = ["mode", "permissions", "pin", "no_pin"])]
        base: Option<String>,
    },

    /// Show a thread's terminals in Rex.app, opening the app if needed.
    #[command(visible_alias = "attach")]
    Switch {
        /// A thread's name or id. The default is the current thread.
        thread: Option<String>,
    },

    /// End a thread. What happens to its work depends on the thread.
    Close {
        /// A thread's name or id, or `cart::` to close cart and every
        /// thread below it, deepest first. The default is the current
        /// thread.
        thread: Option<String>,
        /// Fold into the parent thread.
        #[arg(long)]
        fold: bool,
        /// Keep the revisions and the bookmark, and run no gates.
        #[arg(long)]
        keep: bool,
        /// Propose to trunk through a pull request.
        #[arg(long)]
        pr: bool,
        /// Keep unfinished work in jj as its own revision.
        #[arg(long)]
        unfinished: bool,
        /// Drop the wish to arrive.
        #[arg(long)]
        cancel: bool,
        /// Say that the thread's work is on trunk, when kiki did not
        /// notice. Owner only.
        #[arg(
            long,
            conflicts_with_all = ["fold", "keep", "pr", "unfinished", "cancel"]
        )]
        landed: bool,
        /// The trunk commit that holds the work, for --landed. The default
        /// is trunk's newest commit.
        #[arg(long = "as", value_name = "COMMIT", requires = "landed")]
        as_commit: Option<String>,
    },

    /// Bring an agent back in the same conversation: reopen a closed
    /// thread, or start a stopped or crashed agent again.
    Resume {
        /// Names or ids, `cart::`, `children`, or a state word. The
        /// default is the current thread.
        threads: Vec<String>,
        /// Every open thread whose agent is stopped or crashed.
        #[arg(long, conflicts_with = "threads")]
        all: bool,
        /// Move the thread to this account and resume there.
        #[arg(long)]
        account: Option<String>,
        /// Start the agent even when the live-agent cap is reached.
        #[arg(long)]
        over_limit: bool,
    },

    /// List what waits for you and the choices for each, or take one.
    Inbox {
        /// A thread's name or id. Without one, it only lists.
        thread: Option<String>,
        /// Take this choice without asking.
        #[arg(long)]
        choose: Option<String>,
        /// Your reason, for the choice `reject`.
        #[arg(short = 'm', long = "message")]
        message: Option<String>,
    },

    /// Work with folders that cleanup put away.
    Trash {
        #[command(subcommand)]
        command: TrashCommand,
    },

    /// Run the watcher, which keeps kiki up to date in the background.
    /// Hidden, because any command starts it; see
    /// `docs/reference/book/09-commands.md#hidden-commands`.
    #[command(hide = true)]
    Watch {
        /// Say whether it runs, and when it last caught up.
        #[arg(long, conflicts_with = "stop")]
        status: bool,
        /// Stop it. The next command starts it again.
        #[arg(long)]
        stop: bool,
    },

    /// Tell kiki to manage the jj repo in the current folder.
    Init,

    /// List the repos kiki manages, or make it forget one.
    Repo {
        #[command(subcommand)]
        command: RepoCommand,
    },

    /// Read the settings file, ~/.config/kiki/config.toml.
    Config {
        #[command(subcommand)]
        command: ConfigCommand,
    },

    /// List the accounts your harnesses may run under, or sign in to one.
    Account {
        #[command(subcommand)]
        command: AccountCommand,
    },

    /// What a harness runs at its hooks. Hidden, because only programs run
    /// it; see `docs/reference/book/09-commands.md#hidden-commands`.
    #[command(hide = true)]
    Hook {
        /// The harness's event, such as `Stop`. Missing or unknown names
        /// are allowed, because a hook must not fail on its arguments.
        event: Option<String>,

        /// Anything after the event. Ignored for the same reason.
        #[arg(trailing_var_arg = true, allow_hyphen_values = true, hide = true)]
        rest: Vec<String>,
    },

    /// Say yes, or no, to proposed work that waits for your approval.
    Approve {
        /// A thread's name or id.
        thread: String,
        /// Say no instead. The thread becomes active again.
        #[arg(long, requires = "message")]
        reject: bool,
        /// Your reason, for --reject.
        #[arg(short = 'm', long = "message")]
        message: Option<String>,
    },

    /// Runs one check of proposed work, in the background. Hidden, because
    /// only kiki starts it; see `docs/reference/book/07-publishing.md#checks`.
    #[command(hide = true)]
    RunCheck {
        /// The arrival's id.
        arrival: String,
        /// The exact tip the check judges.
        tip: String,
        /// The check's place in the list, from 0.
        position: i64,
        /// Which try this is, from 1.
        attempt: i64,
    },

    /// What Rex runs in a new agent terminal: claims one launch attempt
    /// and becomes the harness. Hidden, because only kiki asks for it; see
    /// `docs/reference/book/13-architecture/terminal-runtime.md#launching-an-agent-once`.
    #[command(hide = true)]
    Launch {
        /// The thread's id.
        thread: String,
        /// The attempt number from the session row.
        attempt: i64,
    },

    /// What Rex runs in the terminal that `kk account trust` asks for:
    /// becomes the harness with kiki's hooks. Hidden, because only kiki
    /// asks for it.
    #[command(hide = true)]
    LaunchTrust {
        /// The trust request's id.
        request: String,
    },
}

#[derive(Subcommand)]
enum TrashCommand {
    /// List entries, their sizes, and the day each is deleted.
    Ls,
    /// Move a folder back to its old path, as a plain folder.
    Restore {
        /// The entry, as `kk trash ls` names it.
        entry: String,
    },
    /// Delete every entry now, after asking.
    Empty,
}

#[derive(Subcommand)]
enum RepoCommand {
    /// List the repos kiki manages.
    Ls,
    /// Make kiki forget the repo in the current folder. Its revisions and
    /// bookmarks stay in jj.
    Unregister,
}

#[derive(Subcommand)]
enum AccountCommand {
    /// List each account, whether it is signed in on this Mac, and until
    /// when.
    Ls,
    /// Sign in to one account with the harness's own command, such as
    /// `claude auth login`.
    Login {
        /// The account's name from `[harness.<name>] accounts`.
        name: String,
        /// `claude-code` or `codex`. The default is `[defaults] harness`.
        #[arg(long)]
        harness: Option<String>,
        /// Words after `--` go to the harness's own command.
        #[arg(last = true)]
        args: Vec<String>,
    },
    /// Trust kiki's hooks once for one account. It opens the harness in a
    /// Rex terminal, where you run `/hooks` and trust them.
    Trust {
        /// The account's name from `[harness.<name>] accounts`.
        name: String,
        /// Only `codex` needs this, and it is the default.
        #[arg(long)]
        harness: Option<String>,
    },
}

#[derive(Subcommand)]
enum ConfigCommand {
    /// Print the value used here, such as `kk config get limits.live_agents`.
    Get {
        /// A key's dotted name.
        key: String,
    },
    /// Print every key, its value, and where it came from, then any
    /// mistakes in the file.
    Show,
    /// Print the settings file's path.
    Path,
}

/// The groups that `kk --help` lists commands in, in the order of a
/// thread's story: start it, look, steer, and finish
/// (`docs/reference/book/09-commands.md#the-commands-in-groups`).
const HELP_GROUPS: &[(&str, &[&str])] = &[
    (
        "Every day",
        &[
            "new", "ls", "status", "prompt", "switch", "close", "inbox", "approve",
        ],
    ),
    ("For agents", &["done", "sync", "wait"]),
    ("Thread upkeep", &["set", "resume", "events"]),
    ("Setup", &["init", "repo", "config", "account", "trash"]),
];

/// `kk`'s command line, with the help in groups. Clap lists commands in
/// one flat block, so this writes the block itself.
fn command() -> clap::Command {
    let command = Cli::command();
    let line = |name: &str| {
        let found = command.find_subcommand(name)?;
        if found.is_hide_set() {
            return None;
        }
        let about = found.get_about().map(|about| about.to_string());
        let aliases: Vec<&str> = found.get_visible_aliases().collect();
        let alias = match aliases.as_slice() {
            [] => String::new(),
            names => format!(" [alias: {}]", names.join(", ")),
        };
        Some(format!(
            "  {name:<8} {}{alias}\n",
            about.unwrap_or_default()
        ))
    };
    let mut blocks = String::new();
    for (title, names) in HELP_GROUPS {
        let lines: String = names.iter().filter_map(|name| line(name)).collect();
        if !lines.is_empty() {
            blocks.push_str(&format!("{title}:\n{lines}\n"));
        }
    }
    // A new command that nobody put in a group must still show.
    let grouped: Vec<&str> = HELP_GROUPS
        .iter()
        .flat_map(|(_, names)| names.iter().copied())
        .collect();
    let rest: String = command
        .get_subcommands()
        .map(clap::Command::get_name)
        .filter(|name| !grouped.contains(name))
        .filter_map(line)
        .collect();
    if !rest.is_empty() {
        blocks.push_str(&format!("Other:\n{rest}\n"));
    }
    command.help_template(format!(
        "{{about}}\n\n{{usage-heading}} {{usage}}\n\n{blocks}Options:\n{{options}}\n\n\
         Run `kk <command> --help` for one command."
    ))
}

/// Runs the shipped `kk`, with the real programs outside kiki.
pub fn main() -> ExitCode {
    run(Outside::real())
}

/// Runs `kk` with the arguments it was started with, reaching everything
/// outside kiki through `outside`.
///
/// The shipped `kk` and the test program `kk-test` both start here. They
/// differ only in the `outside` they pass, so the tests run the same code
/// that ships (`docs/reference/book/14-testing.md#what-a-fast-end-to-end-test-runs`).
pub fn run(outside: Outside) -> ExitCode {
    let parsed = command()
        .try_get_matches()
        .and_then(|matches| Cli::from_arg_matches(&matches));
    let cli = match parsed {
        Ok(cli) => cli,
        // A hook must never end with code 2: at some events that stops
        // the agent or drops its prompt. So a hook with arguments that clap
        // refuses ends quietly with 0 instead.
        Err(_) if is_hook_call() => return ExitCode::SUCCESS,
        // With `--json`, a mistake in the command is an error object on
        // standard output too, as for every other error
        // (`docs/reference/book/09-commands.md#output-for-scripts`). Help
        // and the version are not mistakes, and print as usual.
        Err(error) if wants_json() && error.use_stderr() => {
            let message = error.render().to_string();
            let first = message
                .lines()
                .next()
                .unwrap_or_default()
                .trim_start_matches("error: ")
                .to_string();
            report(
                true,
                &Failure::new(2, "usage", first).with_next("kk --help"),
            );
            return ExitCode::from(2);
        }
        // Clap prints its own message and ends with code 2 when the command
        // is typed wrong, which matches kiki's exit codes.
        Err(error) => error.exit(),
    };
    if let Some(Command::Hook { event, .. }) = &cli.command {
        return hook(&outside, event.as_deref());
    }
    // A check runner is nobody's agent and must not catch up: the
    // command that started it already did.
    if let Some(Command::RunCheck {
        arrival,
        tip,
        position,
        attempt,
    }) = &cli.command
    {
        return crate::arrive::checks::run(&outside, arrival, tip, *position, *attempt);
    }
    // A mistake in the settings file stops every command with code 2,
    // except `kk config`, which shows the mistake
    // (`docs/reference/book/11-configuration.md#where-settings-live`).
    if !matches!(cli.command, Some(Command::Config { .. })) {
        match config::Config::load() {
            Ok(config) => warn(&config.warnings()),
            Err(failure) => {
                report(cli.json, &failure);
                return ExitCode::from(failure.code);
            }
        }
    }
    // Who is calling, from both signs. `kk launch` (and `kk launch-trust`)
    // becomes a harness and
    // the watcher is nobody's agent, so neither asks.
    let runs_as_itself = matches!(
        cli.command,
        Some(Command::Launch { .. })
            | Some(Command::LaunchTrust { .. })
            | Some(Command::Watch {
                status: false,
                stop: false
            })
    );
    if !runs_as_itself {
        identify_caller(&outside);
    }
    // `kk wait` may end with code 6 and still print its usual answer,
    // with `reached` false (`docs/reference/book/09-commands.md#kk-wait`).
    if let Some(Command::Wait {
        threads,
        state,
        timeout,
    }) = &cli.command
    {
        let request = crate::thread::wait::Request {
            threads: threads.clone(),
            state: state.clone(),
            timeout: timeout.clone(),
        };
        return match wait::wait(&outside, &request) {
            Ok((output, code)) => {
                print(cli.json, &output);
                ExitCode::from(code)
            }
            Err(failure) => {
                report(cli.json, &failure);
                ExitCode::from(failure.code)
            }
        };
    }
    let result = match cli.command {
        // With no command, `kk` opens the TUI. With no terminal, with
        // `--json`, or for an agent, it prints `kk ls` instead
        // (`docs/reference/book/09-commands.md#kk`).
        None if cli.json || crate::caller::is_agent() || !outside.screen.usable() => {
            threads::ls(&outside, false, false)
        }
        None => crate::tui::open(&outside),
        Some(Command::Ls { all, all_repos }) => threads::ls(&outside, all, all_repos),
        Some(Command::New {
            name,
            message,
            base,
            pin,
            harness,
            account,
            mode,
            permissions,
            over_limit,
        }) => threads::new(
            &outside,
            &crate::thread::create::Request {
                name,
                prompt: message,
                base,
                pin,
                harness,
                account,
                mode,
                permissions,
                over_limit,
            },
        ),
        Some(Command::Status { thread }) => threads::status(&outside, thread.as_deref()),
        Some(Command::Events {
            threads,
            since,
            follow,
        }) => events::events(&outside, cli.json, &threads, since, follow),
        Some(Command::Done { message, thread }) => {
            finish::done(&outside, thread.as_deref(), &message)
        }
        Some(Command::Sync { thread }) => finish::sync(&outside, thread.as_deref()),
        Some(Command::Prompt { threads, message }) => wait::prompt(&outside, &threads, &message),
        Some(Command::Wait { .. }) => unreachable!("kk wait returns above"),
        Some(Command::Set {
            thread,
            base: Some(base),
            ..
        }) => finish::detach(&outside, &thread, &base),
        Some(Command::Set {
            thread,
            mode,
            permissions,
            pin,
            no_pin,
            base: None,
        }) => threads::set(
            &outside,
            &crate::thread::set::Request {
                thread,
                mode,
                permissions,
                pin: if pin {
                    Some(true)
                } else if no_pin {
                    Some(false)
                } else {
                    None
                },
            },
        ),
        Some(Command::Switch { thread }) => switch::switch(&outside, thread.as_deref()),
        Some(Command::Close {
            thread,
            landed: true,
            as_commit,
            ..
        }) => lifecycle::landed(&outside, thread.as_deref(), as_commit.as_deref()),
        Some(Command::Close {
            thread,
            fold,
            keep,
            pr,
            unfinished,
            cancel,
            landed: false,
            as_commit: _,
        }) => lifecycle::close(
            &outside,
            &mut confirm::AtTerminal,
            &crate::thread::close::Request {
                // `cart::` names cart and every thread below it
                // (`crate::thread::select`).
                with_children: thread
                    .as_deref()
                    .is_some_and(|word| crate::thread::select::with_all_below(word).is_some()),
                thread: thread.map(|word| {
                    crate::thread::select::with_all_below(&word)
                        .map(str::to_string)
                        .unwrap_or(word)
                }),
                fold,
                keep,
                pr,
                unfinished,
                cancel,
                confirmed: false,
            },
        ),
        Some(Command::Approve {
            thread,
            reject,
            message,
        }) => lifecycle::approve(&outside, &thread, reject.then_some(message).flatten(), None),
        Some(Command::Resume {
            threads,
            all,
            account,
            over_limit,
        }) => lifecycle::resume(&outside, &threads, all, account.as_deref(), over_limit),
        Some(Command::Inbox {
            thread,
            choose,
            message,
        }) => lifecycle::inbox(
            &outside,
            &mut confirm::AtTerminal,
            cli.json,
            thread.as_deref(),
            choose.as_deref(),
            message,
        ),
        Some(Command::Trash { command }) => match command {
            TrashCommand::Ls => lifecycle::trash_ls(&outside),
            TrashCommand::Restore { entry } => lifecycle::trash_restore(&outside, &entry),
            TrashCommand::Empty => lifecycle::trash_empty(&outside),
        },
        Some(Command::Watch { status, stop }) => {
            if status {
                watch::status(&outside)
            } else if stop {
                watch::stop(&outside)
            } else {
                watch::run(&outside)
            }
        }
        Some(Command::Init) => repo::init(&outside),
        Some(Command::Repo { command }) => match command {
            RepoCommand::Ls => repo::ls(&outside),
            RepoCommand::Unregister => repo::unregister(&outside),
        },
        Some(Command::Config { command }) => match command {
            ConfigCommand::Get { key } => settings::get(&outside, &key),
            ConfigCommand::Show => settings::show(&outside),
            ConfigCommand::Path => settings::path(&outside),
        },
        Some(Command::Account { command }) => match command {
            AccountCommand::Ls => account::ls(&outside),
            AccountCommand::Login {
                name,
                harness,
                args,
            } => account::login(&outside, &name, harness.as_deref(), &args),
            AccountCommand::Trust { name, harness } => {
                account::trust(&outside, &name, harness.as_deref())
            }
        },
        // On success it has become the harness and never returns here.
        Some(Command::LaunchTrust { request }) => {
            Err(crate::thread::trust::launcher(&outside, &request))
        }
        // On success it has become the harness and never returns here.
        Some(Command::Launch { thread, attempt }) => {
            Err(crate::thread::launch::launcher(&outside, &thread, attempt))
        }
        Some(Command::Hook { .. }) => unreachable!("hooks return above"),
        Some(Command::RunCheck { .. }) => unreachable!("check runners return above"),
    };
    match result {
        Ok(output) => {
            print(cli.json, &output);
            ExitCode::SUCCESS
        }
        Err(failure) => {
            record_refusal(&outside, &failure);
            report(cli.json, &failure);
            ExitCode::from(failure.code)
        }
    }
}

/// Saves a `refused` event when this caller may not run the command, so
/// `kk events` can answer "did an agent try to open a pull request?"
/// (`docs/reference/book/12-observability.md#events`).
///
/// Exit code 3 means either "this caller may not" or "the owner must be at
/// a terminal". Only the first is a refusal of the caller, so a missing
/// terminal is not saved. This is best effort: with no database yet, or a
/// busy one, the refusal is still printed, just not saved.
fn record_refusal(outside: &Outside, failure: &Failure) {
    if failure.code != 3 || failure.reason == "needs_terminal" {
        return;
    }
    let Some(mut store) = config::state_dir()
        .ok()
        .and_then(|dir| Store::open_for_hook(&dir).ok().flatten())
    else {
        return;
    };
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/"));
    let words: Vec<String> = std::env::args().skip(1).collect();
    let repo = crate::thread::which::current_repo(&store, &cwd)
        .ok()
        .flatten();
    let thread_id = refused_thread(&store, &cwd, &words);
    let actor = crate::caller::actor();
    let at = outside.clock.now_ms();
    let _ = store.write(|tx| {
        crate::store::record_event(
            tx,
            &crate::store::Event {
                at,
                repo_id: repo.as_ref().map(|repo| repo.repo_id.as_str()),
                thread_id: thread_id.as_deref(),
                actor: &actor,
                kind: "refused",
                level: "silent",
                detail: json!({
                    "command": words.join(" "),
                    "reason": failure.reason,
                    "message": failure.message,
                }),
            },
        )
    });
}

/// The thread a refused command was about: the first word that names a
/// thread, as in `kk close auth --pr`, or else the thread the folder or
/// `KIKI_THREAD` means. The command never got far enough to say, so this
/// reads the words again.
fn refused_thread(store: &Store, cwd: &Path, words: &[String]) -> Option<String> {
    use crate::thread::which::{Meant, resolve};
    let named = words
        .iter()
        .skip(1)
        .filter(|word| !word.starts_with('-'))
        .find_map(|word| match resolve(store, Some(word), cwd) {
            Ok(Meant::Thread(id)) => Some(id),
            _ => None,
        });
    named.or_else(|| match resolve(store, None, cwd) {
        Ok(Meant::Thread(id)) => Some(id),
        _ => None,
    })
}

/// Works out the caller before the command runs
/// (`docs/reference/book/04-authority.md#who-is-calling`). It reads the
/// recorded harnesses without migrating or making the database: with no
/// database yet, or one of another version, only `KIKI_THREAD` counts, and
/// the command itself then makes or migrates the file.
fn identify_caller(outside: &Outside) {
    let store = config::state_dir()
        .ok()
        .and_then(|dir| Store::open_for_hook(&dir).ok().flatten());
    crate::caller::identify(outside, store.as_ref());
}

/// Whether `--json` is among the arguments, for a command clap refused.
fn wants_json() -> bool {
    std::env::args_os().skip(1).any(|word| word == "--json")
}

/// Whether the first word that is not a flag is `hook`, as in
/// `kk --json hook Stop`.
fn is_hook_call() -> bool {
    std::env::args_os()
        .skip(1)
        .find(|word| !word.to_string_lossy().starts_with('-'))
        .is_some_and(|word| word == "hook")
}

/// What a command produced: a JSON value for scripts and text for people.
pub(crate) struct Output {
    pub(crate) json: serde_json::Value,
    pub(crate) text: String,
}

impl Output {
    /// For a command that printed as it went, such as `kk events`.
    pub(crate) fn nothing() -> Output {
        Output {
            json: serde_json::Value::Null,
            text: String::new(),
        }
    }
}

/// What every command does first: open the state database and catch up.
pub(crate) struct Started<'a> {
    pub(crate) cx: Context<'a>,
    pub(crate) store: Store,
    /// The folder the command was run in.
    pub(crate) cwd: PathBuf,
}

/// Opens the state database and catches up, as every command does first,
/// even one that only reads
/// (`docs/reference/book/13-architecture/op-log-watcher.md#what-catch-up-does`).
/// Catch-up's warnings go to standard error.
pub(crate) fn begin(outside: &Outside) -> Result<Started<'_>, Failure> {
    let state_dir = config::state_dir()?;
    let mut store = Store::open(&state_dir, outside.stops.as_ref())?;
    let cx = Context::new(outside, state_dir);
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/"));
    let report = catch_up(&cx, &mut store, &Scope::Command { cwd: cwd.clone() })?;
    warn(&report.warnings);
    Ok(Started { cx, store, cwd })
}

/// A path for people to read, with the home folder written as `~`.
///
/// Paths kiki saves have their links resolved, so the home folder is
/// tried both as written and with its links resolved.
pub(crate) fn tilde(path: &Path) -> String {
    let Ok(home) = config::home() else {
        return path.display().to_string();
    };
    let resolved = std::fs::canonicalize(&home).ok();
    for home in std::iter::once(home).chain(resolved) {
        if let Ok(rest) = path.strip_prefix(&home) {
            if rest.as_os_str().is_empty() {
                return "~".to_string();
            }
            return format!("~/{}", rest.display());
        }
    }
    path.display().to_string()
}

/// Prints catch-up's warnings on standard error, which `--json` leaves
/// free, so a script still gets one JSON object.
///
/// While the TUI is open, text on standard error would land in the middle
/// of its screen. So the TUI holds warnings instead ([`hold_warnings`]),
/// and shows them itself.
pub(crate) fn warn(warnings: &[String]) {
    let held = HELD.with(|held| {
        let mut held = held.borrow_mut();
        match held.as_mut() {
            Some(list) => {
                list.extend(warnings.iter().cloned());
                true
            }
            None => false,
        }
    });
    if held {
        return;
    }
    let mut stderr = std::io::stderr().lock();
    for warning in warnings {
        let _ = writeln!(stderr, "kk: {warning}");
    }
}

thread_local! {
    /// Warnings held for the TUI, or `None` when they go to standard error.
    static HELD: std::cell::RefCell<Option<Vec<String>>> = const { std::cell::RefCell::new(None) };
}

/// Starts holding warnings instead of printing them. Each call to
/// [`held_warnings`] then takes the ones gathered so far.
pub(crate) fn hold_warnings() {
    HELD.with(|held| *held.borrow_mut() = Some(Vec::new()));
}

/// The warnings held since the last call.
pub(crate) fn held_warnings() -> Vec<String> {
    HELD.with(|held| {
        held.borrow_mut()
            .as_mut()
            .map(std::mem::take)
            .unwrap_or_default()
    })
}

/// `kk hook <event>`: what a harness runs at its hooks.
///
/// It always lets the agent's tool call go on. When something fails, it
/// ends with code 0 and prints nothing, and the next hook or command
/// catches up. See
/// `docs/reference/book/13-architecture/harness-adapter.md#hooks-never-block`.
///
/// For one of kiki's agents it records what the event says
/// ([`crate::thread::hooks`]). Its speed is measured with
/// `mise run bench:hook` against the budget in
/// `docs/reference/book/13-architecture/crates.md#time-budgets`.
fn hook(outside: &Outside, event: Option<&str>) -> ExitCode {
    // A bug that panics must not print to the agent either. Rust would
    // print the panic message and end with code 101.
    std::panic::set_hook(Box::new(|_| {}));
    let mut code = None;
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        hook_steps(outside, event, &mut |output| {
            code = Some(print_hook(output))
        })
    }));
    ExitCode::from(code.unwrap_or(0))
}

/// Prints a hook's answer and returns its exit code. Only the adapter's
/// own answer may use a code other than 0, such as the 2 that wakes an
/// agent from `kk hook wait`.
fn print_hook(output: &crate::outside::harness::HookOutput) -> u8 {
    let mut stdout = std::io::stdout().lock();
    let _ = stdout.write_all(output.stdout.as_bytes());
    let _ = stdout.flush();
    let mut stderr = std::io::stderr().lock();
    let _ = stderr.write_all(output.stderr.as_bytes());
    let _ = stderr.flush();
    u8::try_from(output.exit_code).unwrap_or(0)
}

/// Runs the hook's steps, and calls `print` once with its answer. A note
/// counts as given only after `print` returns, so a crash before then
/// gives it again at the next chance (`docs/reference/book/05-cascade.md#notes`).
fn hook_steps(
    outside: &Outside,
    event: Option<&str>,
    print: &mut dyn FnMut(&crate::outside::harness::HookOutput),
) -> Result<(), Failure> {
    // A mistake in the settings file stops commands, but a hook must still
    // record what happened, so it reads the file the forgiving way: a bad
    // value is left out and its default used.
    let state_dir = config::Config::read()?.settings(None).paths.state_dir;
    // No file, an older file, or a newer one: the hook does not migrate.
    // The next command does that, as the schema chapter says.
    let Some(mut store) = Store::open_for_hook(&state_dir)? else {
        return Ok(());
    };
    let cx = Context::new(outside, state_dir.clone());
    // `kk hook wait` runs in the background and waits for a wake. It does
    // not catch up: it records nothing until it hands a wake over
    // (`harness-adapter.md#the-native-route`).
    if event == Some("wait") {
        let thread_id = std::env::var("KIKI_THREAD").unwrap_or_default();
        if thread_id.is_empty() {
            return Ok(());
        }
        let harness = cx
            .outside
            .harness(crate::outside::harness::HarnessKind::ClaudeCode);
        if let Some(text) = crate::note::wake::wait_at_stop(&cx, &mut store, &thread_id) {
            let event = crate::outside::harness::HookEvent {
                session_id: None,
                cwd: None,
                permission_mode: None,
                agent_id: None,
                kind: crate::outside::harness::HookKind::Stopped {
                    last_message: None,
                    background_tasks: None,
                    continued: false,
                },
                raw: serde_json::Value::Null,
            };
            print(&harness.reply(&event, &crate::outside::harness::HookReply::Wake(text)));
        }
        return Ok(());
    }
    // A Codex that `kk account trust` opened belongs to no thread. Its
    // `SessionStart` proves that Codex runs kiki's hooks (D-0035).
    if let Some(request) = std::env::var(crate::thread::trust::TRUST_VARIABLE)
        .ok()
        .filter(|id| !id.is_empty())
    {
        if event == Some("SessionStart") {
            crate::thread::trust::reported(&mut store, &request, cx.now())?;
        }
        return Ok(());
    }
    // A harness runs its hooks in the agent's folder, so the repo is the
    // one around the current folder.
    let here = std::env::current_dir()
        .map_err(|error| Failure::failed("no_cwd", format!("no current folder: {error}")))?;
    let _newest = catchup::newest_operation(&here);
    let recorded = match event {
        Some(event) => crate::thread::hooks::record(&cx, &mut store, event, read_hook_input)?,
        None => Default::default(),
    };
    // At a safe moment, catch-up may also finish this thread's update that
    // a crash cut short.
    cx.set_moment(recorded.moment);
    // A hook of one of kiki's agents then catches up for its own thread:
    // that thread's jj facts, processes, and interrupted work
    // (`docs/reference/book/13-architecture/op-log-watcher.md#what-catch-up-does`).
    // With nothing changed it only lists jj's operation heads, so it stays
    // fast.
    //
    // It comes after the record, not before. At `SessionEnd` the harness
    // may exit while its hook runs. Catching up first would find the
    // process gone with no goodbye recorded, and call it a crash.
    if let Some(thread_id) = std::env::var("KIKI_THREAD")
        .ok()
        .filter(|id| !id.is_empty())
    {
        let _ = catchup::catch_up_only(&cx, &mut store, &catchup::Scope::Hook { thread_id });
    }
    let answer = crate::thread::hooks::update_now(&cx, &mut store, recorded);
    print(&answer.output);
    crate::thread::hooks::printed(&cx, &mut store, &answer);
    // A hook starts a missing watcher too (catch-up's last step).
    crate::watch::start_if_missing(&cx);
    Ok(())
}

/// The event's details, which the harness writes to standard input. A
/// terminal is never read, because nobody would type the end of it.
///
/// A harness that writes the details but never closes the input would
/// make a plain "read to the end" wait forever, and the agent with it. So
/// reading stops as soon as the bytes form one whole JSON value, at the
/// end of the input, or after [`HOOK_INPUT_WAIT`], whichever comes first.
fn read_hook_input() -> Vec<u8> {
    use std::io::{IsTerminal, Read};
    use std::sync::mpsc;
    let stdin = std::io::stdin();
    if stdin.is_terminal() {
        return Vec::new();
    }
    let (sender, receiver) = mpsc::channel::<Vec<u8>>();
    // The reader may stay stuck in `read`; it ends with the process.
    std::thread::spawn(move || {
        let mut chunk = [0_u8; 64 * 1024];
        let mut stdin = std::io::stdin().lock();
        loop {
            match stdin.read(&mut chunk) {
                Ok(0) | Err(_) => return,
                Ok(read) => {
                    if sender.send(chunk[..read].to_vec()).is_err() {
                        return;
                    }
                }
            }
        }
    });
    let until = std::time::Instant::now() + HOOK_INPUT_WAIT;
    let mut input = Vec::new();
    loop {
        let left = until.saturating_duration_since(std::time::Instant::now());
        match receiver.recv_timeout(left) {
            Ok(chunk) => {
                input.extend_from_slice(&chunk);
                if serde_json::from_slice::<serde_json::Value>(&input).is_ok() {
                    return input;
                }
            }
            // The end of the input, or no more time.
            Err(_) => return input,
        }
    }
}

/// How long a hook waits for its details. It is well inside the time an
/// agent waits for a hook, and far longer than a harness takes to write
/// them.
const HOOK_INPUT_WAIT: std::time::Duration = std::time::Duration::from_secs(1);

fn print(as_json: bool, output: &Output) {
    if output.json.is_null() && output.text.is_empty() {
        return;
    }
    let mut stdout = std::io::stdout().lock();
    // A closed pipe, as in `kk ls | head -0`, is not worth a second error.
    let _ = if as_json {
        writeln!(stdout, "{}", output.json)
    } else {
        writeln!(stdout, "{}", output.text)
    };
}

fn report(as_json: bool, failure: &Failure) {
    if as_json {
        let error = json!({
            "error": {
                "code": failure.code,
                "reason": failure.reason,
                "message": failure.message,
                "next": failure.next,
            }
        });
        let _ = writeln!(std::io::stdout().lock(), "{error}");
    } else {
        let mut stderr = std::io::stderr().lock();
        let _ = writeln!(stderr, "kk: {}", failure.message);
        for command in &failure.next {
            let _ = writeln!(stderr, "  try: {command}");
        }
    }
}

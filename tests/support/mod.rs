//! The shared test kit. Every test file starts with `mod support;`.
//!
//! A test gets its own home folder ([`Home`]), runs the real `kk` through
//! the test program `kk-test`, and checks what a user could see: output,
//! exit codes, events, files, jj history, and saved rows. See
//! `docs/reference/book/14-testing.md#end-to-end-first`.
//!
//! The fakes keep their files under `$HOME/fakes`, listed by
//! [`kiki::outside::fake::Layout`]. The kit writes and reads those files;
//! the fake programs themselves are parts of `kk-test`
//! (`src/bin/kk-test/main.rs` says which).
//!
//! Rules the kit keeps for you:
//!
//! - No test sleeps. [`wait_for`] checks a condition until a time limit.
//! - Time is the fake clock's: [`Home::set_clock`] and [`Home::advance_clock`].
//! - jj gives the same ids every run: every `jj` goes through the shim in
//!   `$HOME/fakes/bin`, which fixes jj's random seed and times.
//! - A scratch repository is copied from a template built once
//!   ([`Home::repo`]), not rebuilt for each test.
//! - Programs skip flushes to disk, which made parallel tests wait on each
//!   other. `no_flush.c` says why that is safe.
//! - A `kk` started in the background ([`Home::spawn_kk`]) is killed when
//!   the test ends, and a wait on it fails at once if it exits.

// Each test file uses a different part of the kit.
#![allow(dead_code)]

#[cfg(not(feature = "fakes"))]
compile_error!("the tests need the `fakes` feature; run them with `mise run test`");

use std::ffi::OsString;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

pub use kiki::outside::fake::{Layout, MARKER, bump_counter, read_lines};
use kiki::outside::processes::Lookup;
use kiki::outside::{Liveness, OsProcesses, ProcessId, Processes};
use serde_json::{Value, json};

/// The test program: `kk` with fakes, and the fake programs.
pub const KK_TEST: &str = env!("CARGO_BIN_EXE_kk-test");
/// The shipped `kk`, with no fakes.
pub const KK: &str = env!("CARGO_BIN_EXE_kk");

/// The names `kk-test` answers to, each a fake program.
const FAKE_PROGRAMS: &[&str] = &["jj", "rex", "claude", "codex", "gh", "kiki-notify"];

/// The few system folders a test program may find programs in. The
/// developer's own `PATH` is left out, so a real `claude`, `rex`, or `gh`
/// can never run in a test.
const SYSTEM_PATH: &str = "/usr/bin:/bin:/usr/sbin:/sbin";

/// A home folder that only this test uses, deleted when the test ends.
///
/// The folder's path is kept short on purpose. Kiki's Rex socket lives at
/// `$HOME/.local/share/kiki/rex/server.sock`, and macOS allows a socket
/// path of at most 104 bytes. With a long `TMPDIR`, set `KIKI_TEST_TMPDIR`
/// to a shorter folder, or let [`short_base`] pick one.
pub struct Home {
    dir: tempfile::TempDir,
    layout: Layout,
}

impl Home {
    pub fn new() -> Home {
        let dir = tempfile::Builder::new()
            .prefix("k")
            .rand_bytes(4)
            .tempdir_in(short_base())
            .expect("create a temporary home folder");
        let layout = Layout::for_home(dir.path());
        std::fs::create_dir_all(layout.bin()).unwrap();
        std::fs::write(layout.root.join(MARKER), "").unwrap();
        for name in FAKE_PROGRAMS {
            std::os::unix::fs::symlink(KK_TEST, layout.program(name)).unwrap();
        }
        std::fs::create_dir_all(layout.jj()).unwrap();
        std::fs::write(
            layout.jj().join("real"),
            real_jj().as_os_str().as_encoded_bytes(),
        )
        .unwrap();
        std::fs::write(layout.jj().join("config.toml"), JJ_CONFIG).unwrap();
        if let Some(library) = no_flush() {
            std::fs::write(layout.no_flush(), library.as_os_str().as_encoded_bytes()).unwrap();
        }
        Home { dir, layout }
    }

    /// The home folder.
    pub fn path(&self) -> &Path {
        self.dir.path()
    }

    pub fn layout(&self) -> &Layout {
        &self.layout
    }

    pub fn state_dir(&self) -> PathBuf {
        self.path().join(".local/share/kiki")
    }

    pub fn database(&self) -> PathBuf {
        self.state_dir().join("state.db")
    }

    /// The environment every program in a test gets, and nothing else: so
    /// the developer's own settings cannot leak in.
    pub fn env(&self) -> Vec<(String, OsString)> {
        let mut path = OsString::from(self.layout.bin());
        path.push(":");
        path.push(system_programs());
        vec![
            ("HOME".to_string(), self.path().into()),
            ("PATH".to_string(), path),
            ("TMPDIR".to_string(), self.path().into()),
            // The jj shim sets these too, with a fresh seed for each run.
            // They are here so that every jj, shim or not, is predictable.
            (
                "JJ_CONFIG".to_string(),
                self.layout.jj().join("config.toml").into(),
            ),
            ("JJ_USER".to_string(), "Kiki Test".into()),
            ("JJ_EMAIL".to_string(), "test@kiki.invalid".into()),
            ("JJ_TIMESTAMP".to_string(), "2026-12-01T00:00:00Z".into()),
            ("JJ_OP_TIMESTAMP".to_string(), "2026-12-01T00:00:00Z".into()),
            ("JJ_OP_HOSTNAME".to_string(), "kiki-test".into()),
            ("JJ_OP_USERNAME".to_string(), "kiki-test".into()),
            ("JJ_RANDOMNESS_SEED".to_string(), "1".into()),
            // jj starts one worker thread per core, and idle workers spin
            // while they wait. With 16 tests at once, that kept hundreds of
            // threads busy for nothing. One worker is plenty for a test
            // repository.
            // rayon: https://docs.rs/rayon/latest/rayon/struct.ThreadPoolBuilder.html#method.num_threads
            ("RAYON_NUM_THREADS".to_string(), "1".into()),
        ]
        .into_iter()
        .chain(no_flush().map(|library| {
            (
                "DYLD_INSERT_LIBRARIES".to_string(),
                library.as_os_str().to_owned(),
            )
        }))
        .collect()
    }

    /// A command for `program` with this home's environment, run from the
    /// home folder.
    pub fn command(&self, program: impl AsRef<std::ffi::OsStr>) -> Command {
        let mut command = Command::new(program);
        command
            .env_clear()
            .envs(self.env())
            .current_dir(self.path());
        command
    }

    /// Runs `kk` (the test program, with fakes) from the home folder.
    pub fn kk(&self, args: &[&str]) -> Run {
        self.kk_in(self.path(), args)
    }

    /// Runs `kk` from `dir`.
    pub fn kk_in(&self, dir: &Path, args: &[&str]) -> Run {
        let mut command = self.command(KK_TEST);
        command.args(args).current_dir(dir);
        Run::of(command)
    }

    /// Runs `kk` from `dir` with extra environment variables, such as
    /// `KIKI_THREAD`.
    pub fn kk_env(&self, dir: &Path, args: &[&str], extra: &[(&str, &str)]) -> Run {
        let mut command = self.command(KK_TEST);
        command.args(args).current_dir(dir);
        for (name, value) in extra {
            command.env(name, value);
        }
        Run::of(command)
    }

    /// Starts `kk` from `dir` at a terminal, as the owner would run it, so
    /// it may ask a question. See [`Terminal`].
    pub fn kk_at_terminal(&self, dir: &Path, args: &[&str]) -> Terminal {
        self.kk_at_terminal_env(dir, args, &[])
    }

    /// [`Home::kk_at_terminal`] with extra environment variables.
    pub fn kk_at_terminal_env(
        &self,
        dir: &Path,
        args: &[&str],
        extra: &[(&str, &str)],
    ) -> Terminal {
        let mut command = self.command(KK_TEST);
        command.args(args).current_dir(dir);
        for (name, value) in extra {
            command.env(name, value);
        }
        Terminal::start(command)
    }

    /// Runs bare `kk` in `dir` on the scripted screen, which types the
    /// steps in `script` and records what they ask to see. See
    /// `kiki::outside::fake::screen` for the steps.
    pub fn kk_on_screen(&self, dir: &Path, script: &str) -> Screens {
        self.kk_on_screen_env(dir, script, &[])
    }

    /// [`Home::kk_on_screen`] with extra environment variables, such as
    /// `NO_COLOR`.
    pub fn kk_on_screen_env(&self, dir: &Path, script: &str, extra: &[(&str, &str)]) -> Screens {
        std::fs::create_dir_all(self.layout.screen()).unwrap();
        std::fs::write(self.layout.screen().join("script"), script).unwrap();
        let run = self.kk_env(dir, &[], extra);
        std::fs::remove_file(self.layout.screen().join("script")).unwrap();
        Screens::from(run)
    }

    /// Runs `kk hook <event>` in `dir` as a harness would: with the event's
    /// details as JSON on standard input, and extra variables such as
    /// `KIKI_THREAD`.
    pub fn hook(&self, dir: &Path, event: &str, payload: &Value, extra: &[(&str, &str)]) -> Run {
        let mut command = self.command(KK_TEST);
        command.args(["hook", event]).current_dir(dir);
        for (name, value) in extra {
            command.env(name, value);
        }
        Run::with_input(command, payload.to_string().as_bytes())
    }

    /// The settings file, `~/.config/kiki/config.toml`.
    pub fn config_path(&self) -> PathBuf {
        self.path().join(".config/kiki/config.toml")
    }

    /// Writes the settings file.
    pub fn write_config(&self, text: &str) {
        let path = self.config_path();
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    /// Adds only a thread row for `repo_id`, in state `lifecycle`, and
    /// returns its id. It makes an empty folder but no jj workspace, so use
    /// it where only the row matters, such as counting open threads. The
    /// folder is `<home>/<slug>-folder`. [`Home::add_thread`] makes a whole
    /// thread.
    pub fn add_thread_row(&self, repo_id: &str, slug: &str, lifecycle: &str) -> String {
        let thread_id = kiki::store::new_id();
        let now = self.now_ms();
        let folder = self.path().join(format!("{slug}-folder"));
        // A real thread has its folder. Without one, kk inbox and the
        // attention list would report it missing.
        std::fs::create_dir_all(&folder).unwrap();
        self.write_db(|tx| {
            tx.execute(
                "INSERT INTO threads (thread_id, repo_id, slug, lifecycle, mode, permissions,
                   harness, workspace_name, workspace_path, synced_base, base_change,
                   touched_at, created_at)
                 VALUES (?1, ?2, ?3, ?4, 'autonomous', 'reviewed', 'claude-code', ?3, ?5,
                   'c0', 'k0', ?6, ?6)",
                rusqlite::params![
                    thread_id,
                    repo_id,
                    slug,
                    lifecycle,
                    folder.to_str().unwrap(),
                    now
                ],
            )
            .unwrap();
        });
        thread_id
    }

    /// Runs the shipped `kk`, which has no fakes.
    ///
    /// The shipped `kk` starts a real watcher when it finds none, and the
    /// kit has no record to end it by. That watcher could outlive the test
    /// and write into its folder as the folder is deleted. So the test
    /// holds the watcher's lock during the run, and `kk` sees a watcher
    /// already running. With no state folder yet there is no lock to hold,
    /// and making one would change what the test sees.
    pub fn shipped_kk(&self, args: &[&str]) -> Run {
        let _watching = self
            .state_dir()
            .exists()
            .then(|| self.try_lock("watch.lock"));
        let mut command = self.command(KK);
        command.args(args);
        Run::of(command)
    }

    /// Runs one of the fake programs, such as `gh`, by its name.
    pub fn fake(&self, name: &str, args: &[&str]) -> Run {
        let mut command = self.command(self.layout.program(name));
        command.args(args);
        Run::of(command)
    }

    /// Runs jj in `dir` through the shim and returns its output. Fails the
    /// test if jj fails.
    pub fn jj(&self, dir: &Path, args: &[&str]) -> String {
        let run = self.jj_run(dir, args);
        assert_eq!(run.code, Some(0), "jj {args:?} failed: {}", run.stderr);
        run.stdout
    }

    /// Runs jj in `dir` through the shim, with the shim's code running in
    /// this process, so the call starts one program, not two. A call that a
    /// waiting fault matches goes through the `jj` link instead, as
    /// `kiki::outside::fake::jj` explains.
    fn jj_run(&self, dir: &Path, args: &[&str]) -> Run {
        use kiki::outside::fake::jj::{Plan, begin, end, has_fault};
        let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
        if has_fault(&self.layout, &args) {
            let mut command = self.command(self.layout.program("jj"));
            command.args(&args).current_dir(dir);
            return Run::of(command);
        }
        let cwd = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
        match begin(&self.layout, &args, &cwd) {
            Plan::Answer { code, stderr } => Run {
                code: Some(code),
                signal: None,
                stdout: String::new(),
                stderr,
                took: Duration::ZERO,
            },
            Plan::Run {
                program,
                set,
                remove,
                fault,
            } => {
                let mut command = self.command(&program);
                command.args(&args).current_dir(dir);
                for key in &remove {
                    command.env_remove(key);
                }
                command.envs(set);
                let run = Run::of(command);
                end(
                    &self.layout,
                    &args,
                    &cwd,
                    run.code.unwrap_or(1),
                    fault.as_ref(),
                );
                run
            }
        }
    }

    /// The commit id of `rev`, as jj in `dir` sees it.
    pub fn commit(&self, dir: &Path, rev: &str) -> String {
        self.jj(dir, &["log", "--no-graph", "-r", rev, "-T", "commit_id"])
            .trim()
            .to_string()
    }

    /// Writes `file` in the thread's folder and finishes the working
    /// revision with `jj commit`, as an agent may do instead of `kk done`.
    /// Returns the finished commit.
    pub fn finish(&self, thread: &Thread, file: &str, title: &str) -> String {
        std::fs::write(thread.workspace.join(file), format!("{title}\n")).unwrap();
        self.jj(&thread.workspace, &["commit", "-m", title]);
        self.commit(&thread.workspace, "@-")
    }

    /// Moves trunk, as a fetch would: writes `file` in the repo's main
    /// folder, commits it, and pushes `main` to the test's own `origin`, so
    /// `main@origin` moves. Returns the new trunk commit.
    pub fn move_trunk(&self, repo: &Path, file: &str) -> String {
        std::fs::write(repo.join(file), "from trunk\n").unwrap();
        self.jj(repo, &["commit", "-m", &format!("add {file}")]);
        self.jj(repo, &["bookmark", "set", "main", "-r", "@-"]);
        self.jj(repo, &["git", "push", "--bookmark", "main"]);
        self.commit(repo, "main@origin")
    }

    /// Lands work on trunk as a fetch would bring it: makes each commit on
    /// top of trunk in the repo's main folder, then pushes `main` once, so
    /// one fetch brings them all. Each commit has a message and the files
    /// it writes, or removes when the text is `None`. Returns the commits,
    /// oldest first.
    pub fn land(&self, repo: &Path, commits: &[Landed<'_>]) -> Vec<String> {
        self.jj(repo, &["new", "main"]);
        let mut made = Vec::new();
        for (message, files) in commits {
            for (path, text) in *files {
                let path = repo.join(path);
                match text {
                    Some(text) => std::fs::write(&path, text).unwrap(),
                    None => std::fs::remove_file(&path).unwrap(),
                }
            }
            self.jj(repo, &["commit", "-m", message]);
            made.push(self.commit(repo, "@-"));
        }
        self.jj(repo, &["bookmark", "set", "main", "-r", "@-"]);
        self.jj(repo, &["git", "push", "--bookmark", "main"]);
        made
    }

    /// Lands one commit on trunk from a second clone of `origin`, as a
    /// teammate would, with Git alone. This Mac's jj has never seen the
    /// commit. Then the owner runs `jj git fetch` in `repo`, and the
    /// commit comes in for real. Returns the commit.
    pub fn land_from_another_clone(
        &self,
        repo: &Path,
        message: &str,
        files: &[(&str, &str)],
    ) -> String {
        let name = repo.file_name().unwrap().to_str().unwrap();
        let origin = self.path().join(format!("{name}-origin.git"));
        let other = self.path().join(format!("{name}-teammate"));
        let git = |dir: &Path, args: &[&str]| {
            let out = self
                .command("/usr/bin/git")
                .current_dir(dir)
                .args(["-c", "user.name=Teammate", "-c", "user.email=t@example.com"])
                .args(args)
                .output()
                .unwrap();
            assert!(out.status.success(), "git {args:?}: {out:?}");
            String::from_utf8(out.stdout).unwrap()
        };
        if !other.exists() {
            git(
                self.path(),
                &[
                    "clone",
                    "-q",
                    origin.to_str().unwrap(),
                    other.to_str().unwrap(),
                ],
            );
        } else {
            git(&other, &["pull", "-q", "--ff-only"]);
        }
        for (path, text) in files {
            std::fs::write(other.join(path), text).unwrap();
        }
        git(&other, &["add", "-A"]);
        git(&other, &["commit", "-q", "-m", message]);
        git(&other, &["push", "-q", "origin", "HEAD:main"]);
        let commit = git(&other, &["rev-parse", "HEAD"]).trim().to_string();
        self.jj(repo, &["git", "fetch"]);
        commit
    }

    /// The thread's rows in `base_updates`, oldest first, with only the
    /// columns that say where it goes and how far it got.
    pub fn base_updates(&self, thread_id: &str) -> Vec<Value> {
        self.rows(&format!(
            "SELECT shape, from_commit, to_commit, state FROM base_updates
             WHERE thread_id = '{thread_id}' ORDER BY created_at"
        ))
    }

    /// Copies the prepared scratch repository into `<home>/<name>`, with a
    /// bare Git remote `origin` at `<home>/<name>-origin.git`.
    ///
    /// The repository is colocated (jj and Git side by side), like the
    /// owner's own. Trunk is `main@origin`, at one commit, T0, whose files
    /// are `README.md` and `src/app.txt`. The working revision `@` is
    /// empty, on T0.
    pub fn repo(&self, name: &str) -> PathBuf {
        let template = template();
        let repo = self.path().join(name);
        let origin = self.path().join(format!("{name}-origin.git"));
        copy_tree(&template.join("repo"), &repo);
        copy_tree(&template.join("origin.git"), &origin);
        // Point `origin` at this home's copy. jj reads its remotes from
        // Git's settings file, so changing the one `url` line there does
        // what `jj git remote set-url` does, without starting jj.
        let config = repo.join(".git/config");
        let text = std::fs::read_to_string(&config).unwrap();
        let mut urls = 0;
        let text: String = text
            .lines()
            .map(|line| {
                if line.trim_start().starts_with("url = ") {
                    urls += 1;
                    format!("\turl = {}\n", origin.display())
                } else {
                    format!("{line}\n")
                }
            })
            .collect();
        assert_eq!(urls, 1, "the template should have one remote, origin");
        std::fs::write(&config, text).unwrap();
        repo
    }

    /// Sets the fake clock, in milliseconds since 1970.
    pub fn set_clock(&self, ms: i64) {
        std::fs::write(self.layout.clock(), ms.to_string()).unwrap();
    }

    /// Moves the fake clock forward.
    pub fn advance_clock(&self, by: Duration) {
        self.set_clock(self.now_ms() + by.as_millis() as i64);
    }

    pub fn now_ms(&self) -> i64 {
        self.layout.now_ms()
    }

    /// Makes the next `kk-test` that reaches `point` kill itself there.
    pub fn stop_at(&self, point: &str) {
        std::fs::write(self.layout.stop_at(), point).unwrap();
    }

    /// Leaves a one-time fault for the jj shim. See `src/bin/kk-test/jj_shim.rs`.
    pub fn jj_fault(&self, name: &str, fault: Value) {
        write_fault(&self.layout.jj().join("faults"), name, &fault);
    }

    /// Leaves a one-time fault for the fake Rex server. See
    /// `src/bin/kk-test/fake_rex.rs`.
    pub fn rex_fault(&self, name: &str, fault: Value) {
        write_fault(&self.layout.rex().join("faults"), name, &fault);
    }

    /// Gives the scripted harness its steps. `name` is a thread id, a
    /// workspace folder's name, or `default`. See
    /// `src/bin/kk-test/scripted_harness.rs`.
    pub fn harness_script(&self, name: &str, script: Value) {
        let dir = self.layout.harness().join("scripts");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(format!("{name}.json")), script.to_string()).unwrap();
    }

    /// Records that the Codex account `account` trusts kiki's hooks, in
    /// kiki's database and in the fake Codex's own list, as
    /// `kk account trust` would end. See `kk-test drive trust`.
    pub fn trust_codex(&self, account: &str) {
        self.drive(&["trust", account]).expect_ok();
    }

    /// Sends a prompt to a scripted harness's session, as if typed. It
    /// shares one counter with `codex queue`, so prompts keep their order.
    pub fn send_prompt(&self, session: &str, text: &str) {
        let inbox = self.layout.harness().join("inbox").join(session);
        std::fs::create_dir_all(&inbox).unwrap();
        let number = bump_counter(&self.layout.harness().join("inbox-counter"));
        let partial = inbox.join(format!(".{number:08}.partial"));
        std::fs::write(&partial, text).unwrap();
        std::fs::rename(&partial, inbox.join(format!("{number:08}.txt"))).unwrap();
    }

    /// What the scripted harnesses did, one entry per line.
    pub fn harness_log(&self) -> Vec<Value> {
        read_lines(&self.layout.harness().join("log.jsonl"))
    }

    /// Waits until the harness of `thread_id` has run its `count`th hook
    /// for `event`, and returns that log entry. The harness logs a hook
    /// after the hook has ended, so kiki's records are written by then.
    pub fn hook_done(&self, thread_id: &str, event: &str, count: usize) -> Value {
        wait_for(
            &format!("{event} hook number {count}"),
            Duration::from_secs(10),
            || {
                self.harness_log()
                    .into_iter()
                    .filter(|entry| {
                        entry["kind"] == "hook"
                            && entry["event"] == event
                            && entry["thread"] == thread_id
                    })
                    .nth(count - 1)
            },
        )
    }

    /// Every request the fake Rex server received.
    pub fn rex_requests(&self) -> Vec<Value> {
        read_lines(&self.layout.rex().join("requests.jsonl"))
    }

    /// Asserts that kiki never typed into a terminal
    /// (`docs/reference/book/02-invariants.md`). Each request to the fake
    /// Rex server must be one that kiki may make, none of which carries
    /// text into a terminal. A list of what is allowed catches a typing
    /// call under any new name, which a list of what is banned would miss.
    pub fn assert_nothing_typed(&self) {
        const ALLOWED: &[&str] = &[
            "server.status",
            "server.version",
            "server.stop",
            "session.create",
            "session.destroy",
            "session.list",
            "session.list_blocks",
            "session.list_clients",
            "session.new_window",
            "session.set_label",
            "session.bootstrap",
            "session.attach",
            "session.attach_all",
            "session.view",
            "client.list",
            "block.close",
        ];
        for request in self.rex_requests() {
            let method = request["method"].as_str().unwrap_or_default();
            // Showing a thread in Rex.app selects its session, and nothing
            // more (`kk switch`).
            let shows =
                method == "client.perform" && request["payload"]["action"] == "select_session";
            assert!(
                ALLOWED.contains(&method) || shows,
                "kiki sent {method}, which may type into a terminal: {request}"
            );
        }
    }

    /// Every call of the fake `gh`.
    pub fn gh_calls(&self) -> Vec<Value> {
        read_lines(&self.layout.gh().join("calls.jsonl"))
    }

    /// Every notification sent through the fake notifier.
    pub fn notifications(&self) -> Vec<Value> {
        read_lines(&self.layout.notify().join("sent.jsonl"))
    }

    /// Every jj run through the shim.
    pub fn jj_calls(&self) -> Vec<Value> {
        read_lines(&self.layout.jj().join("calls.jsonl"))
    }

    /// Opens the state database for reading.
    pub fn db(&self) -> rusqlite::Connection {
        rusqlite::Connection::open_with_flags(
            self.database(),
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .expect("open the state database")
    }

    /// Runs a query and returns each row as a JSON object, keyed by column.
    pub fn rows(&self, sql: &str) -> Vec<Value> {
        let conn = self.db();
        let mut statement = conn.prepare(sql).expect("prepare the query");
        let names: Vec<String> = statement
            .column_names()
            .map(|name| name.to_string())
            .collect();
        statement
            .query_map([], |row| {
                let mut object = serde_json::Map::new();
                for (at, name) in names.iter().enumerate() {
                    let value = match row.get_ref(at)? {
                        rusqlite::types::ValueRef::Null => Value::Null,
                        rusqlite::types::ValueRef::Integer(n) => json!(n),
                        rusqlite::types::ValueRef::Real(n) => json!(n),
                        rusqlite::types::ValueRef::Text(text) => {
                            json!(String::from_utf8_lossy(text))
                        }
                        rusqlite::types::ValueRef::Blob(bytes) => json!(bytes),
                    };
                    object.insert(name.clone(), value);
                }
                Ok(Value::Object(object))
            })
            .expect("run the query")
            .collect::<Result<_, _>>()
            .expect("read the rows")
    }

    /// The event list, oldest first.
    pub fn events(&self) -> Vec<Value> {
        self.rows("SELECT * FROM events ORDER BY seq")
    }

    /// The events of one kind, oldest first.
    pub fn events_of(&self, kind: &str) -> Vec<Value> {
        self.events()
            .into_iter()
            .filter(|event| event["kind"] == kind)
            .collect()
    }

    /// The saved schema version.
    pub fn schema_version(&self) -> String {
        saved_version(&self.database())
    }

    /// Changes the state database with kiki's own store, in one
    /// transaction. Tests use it to prepare a database whose making is not
    /// what they test.
    pub fn write_db<T>(&self, change: impl FnOnce(&rusqlite::Transaction<'_>) -> T) -> T {
        let mut store = kiki::store::Store::open(&self.state_dir(), &kiki::outside::NoStops)
            .expect("open the store");
        store.write(|tx| Ok(change(tx))).expect("write the store")
    }

    /// Registers `repo` with kiki, as `kk init` would, and returns its id.
    pub fn register(&self, repo: &Path) -> String {
        let root = std::fs::canonicalize(repo).unwrap();
        let heads = kiki::outside::jj::op_heads_dir(&root).expect("a jj repo");
        let repo_id = kiki::store::new_id();
        self.write_db(|tx| {
            tx.execute(
                "INSERT INTO repos (repo_id, root_path, op_heads_path, created_at)
                 VALUES (?1, ?2, ?3, ?4)",
                rusqlite::params![
                    repo_id,
                    root.to_str().unwrap(),
                    heads.to_str().unwrap(),
                    self.now_ms()
                ],
            )
            .unwrap();
        });
        repo_id
    }

    /// kiki's view of the outside in this home, as `kk-test` builds it:
    /// real jj through the shim, and the fakes. A test uses it to call a
    /// part of kiki that no command reaches yet.
    pub fn outside(&self) -> kiki::outside::Outside {
        kiki::outside::fake::outside(&self.layout)
    }

    /// Opens the state database with kiki's own store.
    pub fn store(&self) -> kiki::store::Store {
        kiki::store::Store::open(&self.state_dir(), &kiki::outside::NoStops)
            .expect("open the store")
    }

    /// The names of jj's operation heads in `repo`.
    pub fn op_heads(&self, repo: &Path) -> Vec<String> {
        let heads = kiki::outside::jj::op_heads_dir(repo).expect("a jj repo");
        kiki::outside::jj::list_op_heads(&heads).unwrap()
    }

    /// A lock file in the state folder, such as `thread-<id>.lock`.
    pub fn lock_path(&self, name: &str) -> PathBuf {
        self.state_dir().join("locks").join(name)
    }

    /// Takes one of kiki's locks in the test process, as another `kk`
    /// would. The lock is freed when the returned file is dropped. Returns
    /// `None` if someone else holds it.
    pub fn try_lock(&self, name: &str) -> Option<std::fs::File> {
        let path = self.lock_path(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let file = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&path)
            .unwrap();
        use std::os::fd::AsRawFd;
        // SAFETY: `flock` only changes the lock on this open file.
        let taken = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0;
        taken.then_some(file)
    }
}

/// One commit for [`Home::land`]: its message, and each file it writes,
/// or removes when the text is `None`.
pub type Landed<'a> = (&'a str, &'a [(&'a str, Option<&'a str>)]);

/// A thread made for a test: its row and its jj workspace.
#[derive(Clone)]
pub struct Thread {
    pub id: String,
    pub slug: String,
    /// The workspace folder, with links resolved, as kiki records it.
    pub workspace: PathBuf,
}

impl Home {
    /// Adds thread `slug` to a registered repo, as `kk new` will leave it:
    /// a jj workspace on trunk in `<home>/<repo>-kiki-<slug>`, named the
    /// same as its folder, and an `active` row for Claude Code under the
    /// account `default`, with no agent. It is faster than `kk new`, so
    /// tests that need no agent use it. The folder name follows
    /// `docs/reference/book/03-threads.md`.
    pub fn add_thread(&self, repo: &Path, repo_id: &str, slug: &str) -> Thread {
        let name = format!(
            "{}-kiki-{slug}",
            repo.file_name().unwrap().to_string_lossy()
        );
        let folder = self.path().join(&name);
        self.jj(
            repo,
            &[
                "workspace",
                "add",
                "--name",
                &name,
                "-r",
                "main",
                folder.to_str().unwrap(),
            ],
        );
        let workspace = std::fs::canonicalize(&folder).unwrap();
        let ids = self.jj(
            repo,
            &[
                "log",
                "-r",
                "main",
                "--no-graph",
                "-T",
                "commit_id ++ \" \" ++ change_id",
            ],
        );
        let (commit, change) = ids.trim().split_once(' ').unwrap();
        let id = kiki::store::new_id();
        let now = self.now_ms();
        self.write_db(|tx| {
            tx.execute(
                "INSERT INTO threads (thread_id, repo_id, slug, lifecycle, mode, permissions,
                   harness, workspace_name, workspace_path, synced_base, base_change,
                   touched_at, created_at)
                 VALUES (?1, ?2, ?3, 'active', 'autonomous', 'reviewed', 'claude-code',
                   ?4, ?5, ?6, ?7, ?8, ?8)",
                rusqlite::params![
                    id,
                    repo_id,
                    slug,
                    name,
                    workspace.to_str().unwrap(),
                    commit,
                    change,
                    now
                ],
            )
            .unwrap();
        });
        Thread {
            id,
            slug: slug.to_string(),
            workspace,
        }
    }

    /// Adds thread `slug` as a child of `parent`, as `kk new --base
    /// <parent>` leaves it, but with no agent: a jj workspace on the
    /// commit `at`, which should be the parent's finished tip, and an
    /// `active` row whose `parent_id` is the parent.
    pub fn add_child(
        &self,
        repo: &Path,
        repo_id: &str,
        slug: &str,
        parent: &Thread,
        at: &str,
    ) -> Thread {
        let name = format!(
            "{}-kiki-{slug}",
            repo.file_name().unwrap().to_string_lossy()
        );
        let folder = self.path().join(&name);
        self.jj(
            repo,
            &[
                "workspace",
                "add",
                "--name",
                &name,
                "-r",
                at,
                folder.to_str().unwrap(),
            ],
        );
        let workspace = std::fs::canonicalize(&folder).unwrap();
        let change = self.jj(repo, &["log", "-r", at, "--no-graph", "-T", "change_id"]);
        let id = kiki::store::new_id();
        let now = self.now_ms();
        self.write_db(|tx| {
            tx.execute(
                "INSERT INTO threads (thread_id, repo_id, slug, lifecycle, parent_id, mode,
                   permissions, harness, workspace_name, workspace_path, synced_base,
                   base_change, touched_at, created_at)
                 VALUES (?1, ?2, ?3, 'active', ?4, 'autonomous', 'reviewed', 'claude-code',
                   ?5, ?6, ?7, ?8, ?9, ?9)",
                rusqlite::params![
                    id,
                    repo_id,
                    slug,
                    parent.id,
                    name,
                    workspace.to_str().unwrap(),
                    at,
                    change.trim(),
                    now
                ],
            )
            .unwrap();
        });
        Thread {
            id,
            slug: slug.to_string(),
            workspace,
        }
    }

    /// Gives a thread made by [`Home::add_thread`] its bookmark, as
    /// `kk new` does: one named like the thread, on trunk, and recorded as
    /// where kiki put it.
    pub fn add_bookmark(&self, repo: &Path, thread: &Thread) {
        self.jj(repo, &["bookmark", "create", &thread.slug, "-r", "main"]);
        let commit = self.jj(
            repo,
            &["log", "--no-graph", "-r", "main", "-T", "commit_id"],
        );
        self.write_db(|tx| {
            tx.execute(
                "UPDATE threads SET bookmark = ?1, bookmark_commit = ?2 WHERE thread_id = ?3",
                rusqlite::params![thread.slug, commit.trim(), thread.id],
            )
            .unwrap();
        });
    }

    /// Saves a `prompt` note for a thread. The next new harness gets the
    /// oldest waiting one as its first prompt.
    pub fn add_prompt(&self, thread_id: &str, text: &str) {
        let now = self.now_ms();
        self.write_db(|tx| {
            tx.execute(
                "INSERT INTO notes (note_id, thread_id, kind, text, cause, created_at)
                 VALUES (?1, ?2, 'prompt', ?3, ?1, ?4)",
                rusqlite::params![kiki::store::new_id(), thread_id, text, now],
            )
            .unwrap();
        });
    }

    /// Runs `kk-test drive`, which reaches library steps that no command
    /// reaches yet. See `src/bin/kk-test/drive.rs`.
    pub fn drive(&self, args: &[&str]) -> Run {
        let mut command = self.command(KK_TEST);
        command.arg("drive").args(args);
        Run::of(command)
    }

    /// [`Home::drive`] with extra environment variables.
    pub fn drive_env(&self, args: &[&str], extra: &[(&str, &str)]) -> Run {
        let mut command = self.command(KK_TEST);
        command.arg("drive").args(args);
        for (name, value) in extra {
            command.env(name, value);
        }
        Run::of(command)
    }

    /// Starts `kk-test drive` and returns at once, for a test that must
    /// act while it waits.
    pub fn drive_in_background(&self, args: &[&str]) -> std::process::Child {
        let mut command = self.command(KK_TEST);
        command
            .arg("drive")
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        command.spawn().expect("start kk-test drive")
    }

    /// Lets commands and hooks in this home start the watcher, as they do
    /// outside tests. Other tests leave it off, so no watcher changes
    /// things behind their backs.
    pub fn allow_watcher(&self) {
        std::fs::create_dir_all(self.layout.watch()).unwrap();
        std::fs::write(self.layout.watch().join("autostart"), "").unwrap();
    }

    /// Each watcher started in this home, oldest first: by a command, a
    /// hook, or [`Home::start_watcher`].
    pub fn watch_starts(&self) -> Vec<Value> {
        read_lines(&self.layout.watch().join("starts.jsonl"))
    }

    /// Runs `kk watch` from `program` (normally `kk-test`) in the
    /// background, and records it so the kit ends it with the test.
    pub fn spawn_watcher_from(&self, program: &Path) -> Watching {
        let mut command = self.command(program);
        command
            .arg("watch")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let child = command.spawn().expect("start kk watch");
        kiki::outside::fake::append_line(
            &self.layout.watch().join("starts.jsonl"),
            &json!({
                "pid": child.id(),
                "start_time": kiki::outside::fake::start_time_of(child.id()),
            }),
        );
        Watching { child: Some(child) }
    }

    /// Starts `kk watch` in the background and waits for its first
    /// catch-up.
    pub fn start_watcher(&self) -> Watching {
        let child = self.spawn_watcher_from(Path::new(KK_TEST));
        let pid = child.id() as i64;
        wait_for(
            "the watcher's first catch-up",
            Duration::from_secs(10),
            || (self.watch_last()["pid"] == pid).then_some(()),
        );
        child
    }

    /// One value from the `meta` table.
    pub fn meta(&self, key: &str) -> Option<String> {
        if !self.database().exists() {
            return None;
        }
        self.db()
            .query_row("SELECT value FROM meta WHERE key = ?1", [key], |row| {
                row.get(0)
            })
            .ok()
    }

    /// What the watcher's last catch-up did, from `meta`.
    pub fn watch_last(&self) -> Value {
        self.meta("watch.last")
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or(Value::Null)
    }

    /// What each program that waits on the fake clock waits for. See
    /// `kiki::outside::fake::FakeClock`.
    pub fn waits(&self) -> Vec<Value> {
        let Ok(entries) = std::fs::read_dir(self.layout.waits()) else {
            return Vec::new();
        };
        entries
            .filter_map(|entry| {
                let path = entry.ok()?.path();
                if path.extension()? != "json" {
                    return None;
                }
                serde_json::from_slice(&std::fs::read(path).ok()?).ok()
            })
            .collect()
    }

    /// Gives a thread made by [`Home::add_thread`] a saved conversation:
    /// one harness run that ended, as a closed thread's agent leaves.
    /// `kk resume` resumes the newest saved conversation, and refuses a
    /// thread that has none. Returns the harness's session id.
    pub fn save_conversation(&self, thread: &Thread) -> String {
        let session_id = kiki::store::new_id();
        let conversation = format!("saved-{}", &session_id[session_id.len() - 8..]);
        let now = self.now_ms();
        self.write_db(|tx| {
            tx.execute(
                "INSERT INTO sessions (session_id, thread_id, attempt, reason, state,
                   harness_session_id, turn, deadline, ended_at, end_reason, created_at)
                 VALUES (?1, ?2,
                   (SELECT COALESCE(MAX(attempt), 0) + 1 FROM sessions WHERE thread_id = ?2),
                   'new', 'ended', ?3, 'finished', ?4, ?4, 'ended', ?4)",
                rusqlite::params![session_id, thread.id, conversation, now],
            )
            .unwrap();
        });
        conversation
    }

    /// Waits until process `pid` waits on the fake clock for `why`, and
    /// returns the time it waits until.
    pub fn waiting_until(&self, pid: u32, why: &str) -> i64 {
        wait_for(
            &format!("process {pid} to wait for {why}"),
            Duration::from_secs(10),
            || {
                self.waits()
                    .into_iter()
                    .find(|wait| wait["pid"] == pid && wait["why"] == why)
                    .and_then(|wait| wait["until"].as_i64())
            },
        )
    }

    /// Each start of the fake Rex server, oldest first.
    pub fn rex_starts(&self) -> Vec<Value> {
        read_lines(&self.layout.rex().join("starts.jsonl"))
    }

    /// Each terminal the fake Rex server started, oldest first.
    pub fn rex_blocks(&self) -> Vec<Value> {
        read_lines(&self.layout.rex().join("blocks.jsonl"))
    }

    /// What one fake terminal printed.
    pub fn rex_block_output(&self, block_id: &str) -> String {
        let name = format!("{}.log", block_id.replace(':', "-"));
        std::fs::read_to_string(self.layout.rex().join("blocks").join(name)).unwrap_or_default()
    }

    /// The scripted harnesses that started, one log entry each.
    pub fn harness_starts(&self) -> Vec<Value> {
        self.harness_log()
            .into_iter()
            .filter(|entry| entry["kind"] == "start")
            .collect()
    }
}

impl Home {
    /// Starts `kk` from `dir` and returns at once, for a test that must act
    /// while it runs, such as moving the fake clock. Its input is empty,
    /// and its output is kept for [`Background::finish`].
    pub fn spawn_kk(&self, dir: &Path, args: &[&str]) -> Background {
        self.spawn_kk_env(dir, args, &[])
    }

    /// [`Home::spawn_kk`] with extra environment variables, such as
    /// `KIKI_THREAD` for a `kk` that an agent runs.
    pub fn spawn_kk_env(&self, dir: &Path, args: &[&str], extra: &[(&str, &str)]) -> Background {
        let mut command = self.command(KK_TEST);
        command.envs(extra.iter().copied());
        command
            .args(args)
            .current_dir(dir)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let child = command.spawn().expect("start kk");
        Background {
            child: Some(child),
            what: format!("kk {}", args.join(" ")),
        }
    }
}

/// A stand-in for a running harness, for tests that send its hooks by
/// hand with [`Home::agent_hook`]. Its session row is `running`, and its
/// process is a real one, so catch-up sees a live agent.
///
/// The process is a small shell that waits on its input and starts
/// nothing. [`LiveAgent::start_program`] makes it start one program below
/// itself, as an agent's background command would; [`LiveAgent::end_program`]
/// ends that program again. Dropping it ends everything.
pub struct LiveAgent {
    pub thread_id: String,
    pub workspace: PathBuf,
    /// The harness's own session id, which its hooks report.
    pub session: String,
    /// Kiki's row for this run.
    pub session_id: String,
    pub harness: String,
    process: std::process::Child,
}

impl LiveAgent {
    pub fn pid(&self) -> u32 {
        self.process.id()
    }

    /// Makes the harness start one program below itself, a `sleep`, and
    /// waits until the system lists it. Returns its process number.
    pub fn start_program(&mut self) -> i32 {
        use std::io::Write;
        let stdin = self.process.stdin.as_mut().expect("the harness's input");
        stdin.write_all(b"go\n").unwrap();
        stdin.flush().unwrap();
        let pid = self.pid() as i32;
        wait_for("the harness's program", Duration::from_secs(10), || {
            OsProcesses.descendants(pid).first().map(|child| child.pid)
        })
    }

    /// Ends the program that [`LiveAgent::start_program`] started.
    pub fn end_program(&mut self, child: i32) {
        // SAFETY: this only sends a signal to the test's own program.
        unsafe {
            libc::kill(child, libc::SIGKILL);
        }
        let pid = self.pid() as i32;
        wait_for(
            "the harness's program to end",
            Duration::from_secs(10),
            || OsProcesses.descendants(pid).is_empty().then_some(()),
        );
    }
}

impl Drop for LiveAgent {
    fn drop(&mut self) {
        let pid = self.process.id() as i32;
        for child in OsProcesses.descendants(pid) {
            // SAFETY: these are the test's own programs.
            unsafe {
                libc::kill(child.pid, libc::SIGKILL);
            }
        }
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

impl Home {
    /// Gives `thread` a live agent of `harness` (`claude-code` or
    /// `codex`) that has just started: its session-start hook came, and
    /// no prompt yet. A thread whose last run ended gets the next attempt.
    /// It is faster than `kk-test drive start`, and the test sends each
    /// hook itself.
    pub fn live_agent(&self, thread: &Thread, harness: &str) -> LiveAgent {
        // `read` is part of the shell, so it waits without starting any
        // program. The first line starts one program; the second never
        // comes, so the shell stays.
        let process = Command::new("/bin/sh")
            .args(["-c", "read first; /bin/sleep 600 & read second"])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("start a stand-in harness");
        let pid = process.id();
        let start_time = kiki::outside::fake::start_time_of(pid).expect("its start time");
        let session_id = kiki::store::new_id();
        let session = format!("harness-{}", &session_id[session_id.len() - 8..]);
        let now = self.now_ms();
        self.write_db(|tx| {
            tx.execute(
                "UPDATE threads SET harness = ?1 WHERE thread_id = ?2",
                rusqlite::params![harness, thread.id],
            )
            .unwrap();
            tx.execute(
                "INSERT INTO sessions (session_id, thread_id, attempt, reason, state, pid,
                   start_time, harness_session_id, turn, background, last_hook, last_hook_at,
                   deadline, created_at)
                 VALUES (?1, ?2,
                   (SELECT COALESCE(MAX(attempt), 0) + 1 FROM sessions WHERE thread_id = ?2),
                   'new', 'running', ?3, ?4, ?5, 'idle', 0, 'SessionStart', ?6, ?6, ?6)",
                rusqlite::params![session_id, thread.id, pid, start_time, session, now],
            )
            .unwrap();
        });
        LiveAgent {
            thread_id: thread.id.clone(),
            workspace: thread.workspace.clone(),
            session,
            session_id,
            harness: harness.to_string(),
            process,
        }
    }

    /// Sends one of `agent`'s hooks, `kk hook <event>`, as its harness
    /// would: in its folder, with `KIKI_THREAD`, and with `fields` added to
    /// the usual payload.
    pub fn agent_hook(&self, agent: &LiveAgent, event: &str, fields: Value) -> Run {
        self.hook(
            &agent.workspace,
            event,
            &agent_payload(agent, event, fields),
            &[("KIKI_THREAD", &agent.thread_id)],
        )
    }

    /// [`Home::agent_hook`] in the background, for a hook that is expected
    /// to wait.
    pub fn agent_hook_in_background(
        &self,
        agent: &LiveAgent,
        event: &str,
        fields: Value,
    ) -> Background {
        use std::io::Write;
        let mut command = self.command(KK_TEST);
        command
            .args(["hook", event])
            .current_dir(&agent.workspace)
            .env("KIKI_THREAD", &agent.thread_id)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = command.spawn().expect("start kk hook");
        let input = agent_payload(agent, event, fields).to_string();
        let mut stdin = child.stdin.take().unwrap();
        stdin.write_all(input.as_bytes()).unwrap();
        drop(stdin);
        Background {
            child: Some(child),
            what: format!("kk hook {event}"),
        }
    }
}

impl Home {
    /// Runs `kk` in `dir` the way a program that a harness started would,
    /// but with no `KIKI_THREAD`: the case of an agent that cleared it.
    ///
    /// A small shell plays the harness. Its process number and start time
    /// are recorded as `thread_id`'s running agent, and it starts `kk` as
    /// its child, so `kk` finds a recorded harness among its parents
    /// (`docs/reference/book/04-authority.md#who-is-calling`). The thread
    /// must have no live agent yet. Returns how `kk` ended.
    pub fn kk_below_harness(&self, thread_id: &str, dir: &Path, args: &[&str]) -> Run {
        use std::io::Write;
        let started = Instant::now();
        // `read` waits for the go-ahead, which comes once the row is saved.
        // The `exit` after `kk` keeps a shell from replacing itself with
        // `kk`, which would leave no harness above it, and passes on its
        // exit code.
        let mut command = self.command("/bin/sh");
        command
            .args(["-c", r#"read go; "$0" "$@"; exit $?"#, KK_TEST])
            .args(args)
            .current_dir(dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = command.spawn().expect("start a stand-in harness");
        let start_time =
            kiki::outside::fake::start_time_of(child.id()).expect("the stand-in's start time");
        let session_id = kiki::store::new_id();
        let now = self.now_ms();
        self.write_db(|tx| {
            tx.execute(
                "INSERT INTO sessions (session_id, thread_id, attempt, reason, state, pid,
                   start_time, harness_session_id, turn, background, last_hook, last_hook_at,
                   deadline, created_at)
                 VALUES (?1, ?2,
                   (SELECT COALESCE(MAX(attempt), 0) + 1 FROM sessions WHERE thread_id = ?2),
                   'new', 'running', ?3, ?4, ?5, 'working', 0, 'SessionStart', ?6, ?6, ?6)",
                rusqlite::params![
                    session_id,
                    thread_id,
                    child.id(),
                    start_time,
                    format!("below-{}", &session_id[session_id.len() - 8..]),
                    now
                ],
            )
            .unwrap();
        });
        let mut stdin = child.stdin.take().unwrap();
        stdin.write_all(b"go\n").unwrap();
        drop(stdin);
        let mut run = finish(child);
        run.took = started.elapsed();
        // The stand-in has ended, so the next call may record another.
        self.write_db(|tx| {
            tx.execute(
                "UPDATE sessions SET state = 'ended', end_reason = 'ended', ended_at = ?1
                 WHERE session_id = ?2",
                rusqlite::params![now, session_id],
            )
            .unwrap();
        });
        run
    }
}

fn agent_payload(agent: &LiveAgent, event: &str, fields: Value) -> Value {
    let mut payload = json!({
        "session_id": agent.session,
        "cwd": agent.workspace,
        "hook_event_name": event,
    });
    if let Value::Object(fields) = fields {
        for (key, value) in fields {
            payload[key] = value;
        }
    }
    payload
}

/// The text a hook added for the model, if any: Claude Code's
/// `additionalContext`, or the reason of a `decision: "block"`, which
/// Codex reads as a new prompt. Fails the test if the hook failed.
pub fn context(run: &Run) -> Option<String> {
    run.expect_ok();
    if run.stdout.trim().is_empty() {
        return None;
    }
    let out: Value = serde_json::from_str(&run.stdout).unwrap();
    out["hookSpecificOutput"]["additionalContext"]
        .as_str()
        .or_else(|| out["reason"].as_str())
        .map(str::to_string)
}

/// Any program a test started by hand. Dropping it kills the program, so
/// a failed test leaves nothing running.
pub struct Stray(pub std::process::Child);

impl Drop for Stray {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// A `kk` running in the background. Dropping it kills the program, so a
/// failed test leaves nothing running.
pub struct Background {
    child: Option<std::process::Child>,
    what: String,
}

impl Background {
    /// Like [`wait_for`], but fails at once, with what `kk` printed, if
    /// `kk` ends before `found` returns `Some`. Then a broken `kk` shows
    /// its error instead of a time limit.
    pub fn wait_for<T>(&mut self, what: &str, found: impl FnMut() -> Option<T>) -> T {
        let mut found = found;
        wait_for(what, Duration::from_secs(10), || {
            if let Some(value) = found() {
                return Some(value);
            }
            let child = self.child.as_mut().expect("a running kk");
            if let Ok(Some(_)) = child.try_wait() {
                // Look once more: it may have done the thing, then ended.
                if let Some(value) = found() {
                    return Some(value);
                }
                let run = finish(self.child.take().unwrap());
                panic!(
                    "{} ended before {what}: code {:?}, signal {:?}\nstdout:\n{}\nstderr:\n{}",
                    self.what, run.code, run.signal, run.stdout, run.stderr
                );
            }
            None
        })
    }

    /// The process number of `kk`.
    pub fn id(&self) -> u32 {
        self.child.as_ref().map_or(0, std::process::Child::id)
    }

    /// Waits for `kk` to end and returns how it went.
    pub fn finish(mut self) -> Run {
        finish(self.child.take().expect("a running kk"))
    }
}

impl Drop for Background {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// A `kk watch` that a test started. Dropping it ends the watcher and
/// clears its process away.
pub struct Watching {
    child: Option<std::process::Child>,
}

impl Watching {
    pub fn id(&self) -> u32 {
        self.child.as_ref().map_or(0, std::process::Child::id)
    }

    /// Waits for the watcher to end by itself and returns how it went.
    pub fn finish(mut self) -> Run {
        finish(self.child.take().expect("a running watcher"))
    }
}

impl Drop for Watching {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// Whether a process with this number exists. A zombie counts, so use it
/// only for processes that something reaps.
pub fn process_exists(pid: i64) -> bool {
    // SAFETY: signal 0 only checks that the process exists.
    unsafe { libc::kill(pid as i32, 0) == 0 }
}

/// Waits for a background program to end and returns how it went.
pub fn finish(child: std::process::Child) -> Run {
    let started = Instant::now();
    let output = child.wait_with_output().expect("wait for the program");
    use std::os::unix::process::ExitStatusExt;
    Run {
        code: output.status.code(),
        signal: output.status.signal(),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        took: started.elapsed(),
    }
}

impl Drop for Home {
    /// Ends every program the fakes started, so no test leaves one running.
    ///
    /// Each log keeps a start time next to the process number. The system
    /// soon gives an ended program's number to a new one, often in another
    /// test running at the same time, so a number alone could end the
    /// wrong program.
    fn drop(&mut self) {
        let started = |path: PathBuf, kind: Option<&str>| -> Vec<(i32, Option<i64>)> {
            read_lines(&path)
                .into_iter()
                .filter(|entry| kind.is_none_or(|kind| entry["kind"] == kind))
                .filter_map(|entry| {
                    let pid = entry["pid"].as_i64()? as i32;
                    Some((pid, entry["start_time"].as_i64()))
                })
                .collect()
        };
        for (pid, start_time) in started(self.layout.rex().join("blocks.jsonl"), None) {
            // A terminal's program leads its own process group. While any
            // process is in that group, the system gives no new program
            // its number. So a missing leader still means the group is
            // this test's.
            let ours = match OsProcesses.lookup(pid) {
                Lookup::Found(info) => Some(info.id.start_time) == start_time,
                Lookup::Zombie | Lookup::Missing => true,
                Lookup::Unreadable => false,
            };
            if ours {
                kill(-pid);
            }
        }
        for (pid, start_time) in started(self.layout.watch().join("starts.jsonl"), None)
            .into_iter()
            .chain(started(self.layout.rex().join("starts.jsonl"), None))
            .chain(started(
                self.layout.harness().join("log.jsonl"),
                Some("start"),
            ))
        {
            let Some(start_time) = start_time else {
                continue;
            };
            if OsProcesses.liveness(ProcessId { pid, start_time }) == Liveness::Running {
                kill(pid);
            }
        }
        // Deleting the home here slowed other tests, so it goes to the
        // trash, which a helper empties after the tests end. If the rename
        // fails, the folder is deleted here as before.
        if let Some(name) = self.dir.path().file_name() {
            let _ = std::fs::rename(self.dir.path(), run_folder().join("trash").join(name));
        }
    }
}

fn kill(pid: i32) {
    if pid != 0 && pid != -1 {
        // SAFETY: this only sends a signal.
        unsafe {
            libc::kill(pid, libc::SIGKILL);
        }
    }
}

/// How a program ended, and what it printed.
#[derive(Debug)]
pub struct Run {
    /// The exit code, or `None` if a signal ended it.
    pub code: Option<i32>,
    /// The signal that ended it, if one did.
    pub signal: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    pub took: Duration,
}

impl Run {
    pub fn of(mut command: Command) -> Run {
        let started = Instant::now();
        let output: Output = command
            .stdin(Stdio::null())
            .output()
            .unwrap_or_else(|error| panic!("could not start {command:?}: {error}"));
        use std::os::unix::process::ExitStatusExt;
        Run {
            code: output.status.code(),
            signal: output.status.signal(),
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
            took: started.elapsed(),
        }
    }

    /// Runs `command` with `input` on its standard input.
    pub fn with_input(mut command: Command, input: &[u8]) -> Run {
        use std::io::Write;
        let started = Instant::now();
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap_or_else(|error| panic!("could not start {command:?}: {error}"));
        let _ = child.stdin.take().unwrap().write_all(input);
        let mut run = finish(child);
        run.took = started.elapsed();
        run
    }

    /// Standard output as one JSON object, as `--json` promises.
    pub fn json(&self) -> Value {
        serde_json::from_str(&self.stdout).unwrap_or_else(|error| {
            panic!(
                "stdout is not one JSON object ({error}):\n{}\nstderr:\n{}",
                self.stdout, self.stderr
            )
        })
    }

    /// Fails the test unless the program exited with `code`.
    pub fn expect_code(&self, code: i32) -> &Run {
        assert_eq!(
            self.code,
            Some(code),
            "wanted exit code {code}, signal {:?}\nstdout:\n{}\nstderr:\n{}",
            self.signal,
            self.stdout,
            self.stderr
        );
        self
    }

    pub fn expect_ok(&self) -> &Run {
        self.expect_code(0)
    }
}

/// A `kk` started at a terminal (a "pseudo-terminal", which programs
/// cannot tell from a real one), so it may ask questions.
///
/// Its standard input and standard error are the terminal, where questions
/// are asked. Standard output is a pipe, so `--json` output can still be
/// read on its own.
/// pseudo-terminal: https://en.wikipedia.org/wiki/Pseudoterminal
pub struct Terminal {
    child: std::process::Child,
    /// The test's end of the terminal: what it writes is typed, and what
    /// `kk` writes can be read from it.
    keyboard: std::fs::File,
    screen: std::sync::Arc<std::sync::Mutex<Vec<u8>>>,
    closed: std::sync::mpsc::Receiver<()>,
    started: Instant,
}

impl Terminal {
    fn start(command: Command) -> Terminal {
        Terminal::open(command, None)
    }

    /// Starts `command` with standard output on the terminal too, as a
    /// person's shell runs it, on a terminal `columns` wide and `rows`
    /// tall. Bare `kk` opens its TUI only there. Everything it shows,
    /// including standard output, is in [`Terminal::screen`].
    pub fn whole(command: Command, columns: u16, rows: u16) -> Terminal {
        Terminal::open(command, Some((columns, rows)))
    }

    fn open(mut command: Command, whole: Option<(u16, u16)>) -> Terminal {
        use std::os::fd::{FromRawFd, OwnedFd};
        let (mut main, mut side) = (0, 0);
        let mut size = libc::winsize {
            ws_row: whole.map_or(24, |(_, rows)| rows),
            ws_col: whole.map_or(80, |(columns, _)| columns),
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        // SAFETY: `openpty` only fills in the two numbers it is given, and
        // reads the size.
        let opened = unsafe {
            libc::openpty(
                &mut main,
                &mut side,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &mut size,
            )
        };
        assert_eq!(opened, 0, "could not open a pseudo-terminal");
        // SAFETY: `openpty` just opened both, and nothing else owns them.
        let (main, side) = unsafe { (OwnedFd::from_raw_fd(main), OwnedFd::from_raw_fd(side)) };
        command
            .stdin(Stdio::from(side.try_clone().unwrap()))
            .stderr(Stdio::from(side.try_clone().unwrap()));
        if whole.is_some() {
            command.stdout(Stdio::from(side.try_clone().unwrap()));
        } else {
            command.stdout(Stdio::piped());
        }
        // Make the pseudo-terminal the program's controlling terminal, the
        // one `/dev/tty` opens, as a terminal app does for its shell. The
        // TUI reads keys and the window size there. Without this, a suite
        // run from a terminal would hand the program that outer terminal.
        // controlling terminal: https://www.gnu.org/software/libc/manual/html_node/Controlling-Terminal.html
        // SAFETY: `setsid` and `ioctl` are safe between fork and exec. Standard
        // input is already the pseudo-terminal there.
        unsafe {
            use std::os::unix::process::CommandExt;
            command.pre_exec(|| {
                if libc::setsid() == -1 || libc::ioctl(0, libc::TIOCSCTTY as _, 0) == -1 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let started = Instant::now();
        let child = command.spawn().expect("start kk at a terminal");
        // Close our copies of the program's end, so reading ours ends when
        // the program's copies close.
        drop(command);
        drop(side);
        let keyboard = std::fs::File::from(main);
        let screen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let (done, closed) = std::sync::mpsc::channel();
        let mut reader = keyboard.try_clone().unwrap();
        let shown = screen.clone();
        std::thread::spawn(move || {
            use std::io::Read;
            let mut buffer = [0u8; 4096];
            while let Ok(read) = reader.read(&mut buffer) {
                if read == 0 {
                    break;
                }
                shown.lock().unwrap().extend_from_slice(&buffer[..read]);
            }
            let _ = done.send(());
        });
        Terminal {
            child,
            keyboard,
            screen,
            closed,
            started,
        }
    }

    /// Everything shown on the terminal so far.
    pub fn screen(&self) -> String {
        String::from_utf8_lossy(&self.screen.lock().unwrap()).replace("\r\n", "\n")
    }

    /// Waits until the terminal shows `text`, and returns the screen.
    pub fn wait_for(&self, text: &str) -> String {
        wait_for(
            &format!("the terminal to show {text:?}"),
            Duration::from_secs(10),
            || {
                let screen = self.screen();
                screen.contains(text).then_some(screen)
            },
        )
    }

    /// Types `line` and presses Return.
    pub fn type_line(&mut self, line: &str) {
        use std::io::Write;
        self.keyboard
            .write_all(format!("{line}\n").as_bytes())
            .unwrap();
    }

    /// Types `keys` as they are, with no Return.
    pub fn type_keys(&mut self, keys: &str) {
        use std::io::Write;
        self.keyboard.write_all(keys.as_bytes()).unwrap();
    }

    /// Waits for `kk` to end. The terminal's text is in `stderr`.
    pub fn finish(mut self) -> Run {
        use std::io::Read;
        use std::os::unix::process::ExitStatusExt;
        let mut stdout = String::new();
        if let Some(mut piped) = self.child.stdout.take() {
            piped.read_to_string(&mut stdout).unwrap();
        }
        let status = self.child.wait().unwrap();
        // A program that `kk` left running may hold the terminal open, so
        // wait only a little for the last of its text.
        let _ = self.closed.recv_timeout(Duration::from_secs(2));
        Run {
            code: status.code(),
            signal: status.signal(),
            stdout,
            stderr: self.screen(),
            took: self.started.elapsed(),
        }
    }
}

/// What a run of `kk` on the scripted screen showed.
pub struct Screens {
    pub run: Run,
    /// The text of each `snap` step, in order.
    pub screens: Vec<String>,
    /// The colors of each `colors` step, in order.
    pub colors: Vec<Vec<String>>,
}

impl Screens {
    fn from(run: Run) -> Screens {
        let mut screens = Vec::new();
        let mut colors = Vec::new();
        let mut lines = run.stdout.lines();
        while let Some(line) = lines.next() {
            let part: Vec<&str> = lines
                .by_ref()
                .take_while(|line| *line != "--- end ---")
                .collect();
            match line {
                "--- screen ---" => screens.push(part.join("\n")),
                "--- colors ---" => colors.push(part.iter().map(|line| line.to_string()).collect()),
                _ => panic!(
                    "unexpected output from the scripted screen: {line:?}\n{}",
                    run.stdout
                ),
            }
        }
        Screens {
            run,
            screens,
            colors,
        }
    }

    /// The last screen shown.
    pub fn last(&self) -> &str {
        self.screens.last().map(String::as_str).unwrap_or_else(|| {
            panic!(
                "no screen was shown: {:?} {}",
                self.run.code, self.run.stderr
            )
        })
    }
}

/// Checks `found` until it returns `Some`, and fails the test if `limit`
/// passes first. Use this instead of sleeping: it waits only as long as the
/// condition takes.
pub fn wait_for<T>(what: &str, limit: Duration, mut found: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + limit;
    // Look again soon at first, then less often. Hundreds of tests looking
    // every 2 ms kept the machine too busy to run the programs they waited
    // for.
    let mut pause = Duration::from_millis(1);
    loop {
        if let Some(value) = found() {
            return value;
        }
        assert!(
            Instant::now() < deadline,
            "gave up waiting for {what} after {limit:?}"
        );
        std::thread::sleep(pause);
        pause = (pause * 2).min(Duration::from_millis(10));
    }
}

/// The schema version saved in a database file.
pub fn saved_version(database: &Path) -> String {
    let conn = rusqlite::Connection::open(database).expect("open the state database");
    conn.query_row(
        "SELECT value FROM meta WHERE key = 'schema_version'",
        [],
        |row| row.get(0),
    )
    .expect("read schema_version")
}

fn write_fault(dir: &Path, name: &str, fault: &Value) {
    std::fs::create_dir_all(dir).unwrap();
    let partial = dir.join(format!(".{name}.partial"));
    std::fs::write(&partial, fault.to_string()).unwrap();
    std::fs::rename(&partial, dir.join(format!("{name}.json"))).unwrap();
}

/// jj's settings in every test. Paging and color are off so output is
/// plain text.
const JJ_CONFIG: &str = r#"[user]
name = "Kiki Test"
email = "test@kiki.invalid"

[ui]
paginate = "never"
color = "never"
"#;

/// The longest path a test home holds below itself, the Rex socket:
/// `k` and 4 random characters, then `/.local/share/kiki/rex/server.sock`.
const SOCKET_TAIL: usize = "/kxxxx/.local/share/kiki/rex/server.sock".len();

/// macOS allows a socket path of at most 104 bytes, counting the ending
/// zero byte.
const SOCKET_LIMIT: usize = 103;

/// Where test homes go: `KIKI_TEST_TMPDIR`, or else the system's temporary
/// folder. On macOS `/tmp` is a link to `/private/tmp`, so the shorter
/// spelling names the same folder.
///
/// If that folder is still too long for the Rex socket, the test stops
/// and says so. It does not pick a folder higher up by itself: that folder
/// may be one the tests must not write in, such as the home folder.
fn short_base() -> PathBuf {
    let base = std::env::var_os("KIKI_TEST_TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let base = match base.strip_prefix("/private/tmp") {
        Ok(rest)
            if std::fs::canonicalize("/tmp").is_ok_and(|tmp| tmp == Path::new("/private/tmp")) =>
        {
            Path::new("/tmp").join(rest)
        }
        _ => base,
    };
    let fits = base.as_os_str().len() + SOCKET_TAIL <= SOCKET_LIMIT;
    assert!(
        fits,
        "{} is too long for the Rex socket path ({SOCKET_LIMIT} bytes at most); \
         set KIKI_TEST_TMPDIR to a shorter folder",
        base.display()
    );
    base
}

/// The real jj, found once on the `PATH` that the tests started with.
///
/// A mise shim is skipped. It looks for jj again on its caller's `PATH`,
/// and in a test that finds the jj shim in `$HOME/fakes/bin`. The two
/// would call each other without end, like two mirrors facing each other,
/// and start thousands of programs.
fn real_jj() -> &'static Path {
    static FOUND: OnceLock<PathBuf> = OnceLock::new();
    FOUND.get_or_init(|| {
        let path = std::env::var_os("PATH").expect("PATH is set");
        std::env::split_paths(&path)
            .filter(|dir| !dir.ends_with("mise/shims"))
            .map(|dir| dir.join("jj"))
            .find(|candidate| {
                candidate
                    .metadata()
                    .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
            })
            .expect("jj is on PATH; run the tests with `mise run test`")
    })
}

/// A folder of links to the programs in [`SYSTEM_PATH`], except `tput`,
/// built once and shared by every test. Tests find system programs here.
///
/// Without a terminal, `jj log` runs `tput cols` and `tput lines` to learn
/// the window size, through the crossterm library. That doubled the
/// programs a test started. With no `tput` to find, the start fails at once
/// and jj uses its default width, which no test depends on.
///
/// `git` links to the real program, not to `/usr/bin/git`. That one is a
/// stub that asks `xcrun` where Xcode keeps git, and `xcrun` runs
/// `xcodebuild -license check` unless it remembers the answer. It keeps the
/// answer under `TMPDIR`, which is new in each test, so every
/// `jj workspace add` paid for the check again.
/// xcrun: https://keith.github.io/xcode-man-pages/xcrun.1.html
fn system_programs() -> &'static Path {
    static FOLDER: OnceLock<PathBuf> = OnceLock::new();
    FOLDER.get_or_init(|| {
        let parent = PathBuf::from(env!("CARGO_TARGET_TMPDIR"));
        let done = parent.join("kiki-system-programs-2");
        if done.is_dir() {
            return done;
        }
        let building = tempfile::Builder::new()
            .prefix(".kiki-system-programs-")
            .tempdir_in(&parent)
            .expect("create a folder for the links to system programs");
        if let Ok(found) = Command::new("/usr/bin/xcrun")
            .args(["--find", "git"])
            .output()
            && found.status.success()
        {
            let git = String::from_utf8_lossy(&found.stdout).trim().to_string();
            if Path::new(&git).is_file() {
                std::os::unix::fs::symlink(git, building.path().join("git")).unwrap();
            }
        }
        // The first folder that holds a name wins, as in a search of PATH.
        for folder in SYSTEM_PATH.split(':') {
            let Ok(entries) = std::fs::read_dir(folder) else {
                continue;
            };
            for entry in entries.flatten() {
                let name = entry.file_name();
                let link = building.path().join(&name);
                if name == "tput" || link.symlink_metadata().is_ok() {
                    continue;
                }
                std::os::unix::fs::symlink(entry.path(), link).unwrap();
            }
        }
        // Several test programs may build it at once. Renaming is all or
        // nothing, and the first rename wins, so each finds a whole folder.
        let built = building.keep();
        if std::fs::rename(&built, &done).is_err() {
            let _ = std::fs::remove_dir_all(&built);
        }
        done
    })
}

/// The library that skips flushes to disk, built once from `no_flush.c`.
/// That file says why tests load it.
///
/// It is `None` off macOS, where the library does not apply. Building
/// needs `cc`, which Rust itself needs to link programs on macOS.
fn no_flush() -> Option<&'static Path> {
    static LIBRARY: OnceLock<Option<PathBuf>> = OnceLock::new();
    LIBRARY
        .get_or_init(|| {
            if !cfg!(target_os = "macos") {
                return None;
            }
            const SOURCE: &str = include_str!("no_flush.c");
            let parent = PathBuf::from(env!("CARGO_TARGET_TMPDIR"));
            // The name changes with the source, so an edit builds anew.
            let mut hash = std::collections::hash_map::DefaultHasher::new();
            std::hash::Hash::hash(SOURCE, &mut hash);
            let done = parent.join(format!(
                "kiki-no-flush-{:016x}.dylib",
                std::hash::Hasher::finish(&hash)
            ));
            if done.is_file() {
                return Some(done);
            }
            let building = tempfile::Builder::new()
                .prefix(".kiki-no-flush-")
                .tempdir_in(&parent)
                .expect("create a folder to build the library in");
            let source = building.path().join("no_flush.c");
            std::fs::write(&source, SOURCE).unwrap();
            let built = building.path().join("no_flush.dylib");
            let output = Command::new("cc")
                .args(["-dynamiclib", "-O2", "-o"])
                .arg(&built)
                .arg(&source)
                .output()
                .expect("run cc to build the test library");
            assert!(
                output.status.success(),
                "cc could not build tests/support/no_flush.c: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            // Several test programs may build it at once; renaming is
            // all or nothing, so each finds a whole library.
            std::fs::rename(&built, &done).unwrap();
            Some(done)
        })
        .as_deref()
}

/// The prepared scratch repository, built once and shared by every test.
///
/// It lives in Cargo's folder for test files, under a name that includes
/// the recipe version and jj's version, so a change to either builds a
/// new one. Several test programs may build it at once; each builds in its
/// own folder and renames it into place, and the first rename wins.
fn template() -> &'static Path {
    static TEMPLATE: OnceLock<PathBuf> = OnceLock::new();
    TEMPLATE.get_or_init(|| {
        let version = Command::new(real_jj())
            .arg("--version")
            .output()
            .map(|output| {
                String::from_utf8_lossy(&output.stdout)
                    .trim()
                    .replace([' ', '/'], "-")
            })
            .unwrap_or_default();
        let parent = PathBuf::from(env!("CARGO_TARGET_TMPDIR"));
        let done = parent.join(format!("kiki-template-v1-{version}"));
        if done.join("ready").exists() {
            return done;
        }
        let building = tempfile::Builder::new()
            .prefix(".kiki-template-")
            .tempdir_in(&parent)
            .expect("create a folder for the template")
            .keep();
        build_template(&building);
        std::fs::write(building.join("ready"), "").unwrap();
        if std::fs::rename(&building, &done).is_err() {
            // Another test program finished first. Use its copy.
            let _ = std::fs::remove_dir_all(&building);
        }
        assert!(done.join("ready").exists(), "the template was not built");
        done
    })
}

/// Builds the scratch repository with the real jj. Its seeds are far from
/// the shim's, which count from 1, so no test makes a change id that the
/// template already holds.
fn build_template(dir: &Path) {
    let config = dir.join("jj-config.toml");
    std::fs::write(&config, JJ_CONFIG).unwrap();
    let mut seed = 900_000;
    let mut jj = |cwd: &Path, args: &[&str]| {
        seed += 1;
        let output = Command::new(real_jj())
            .args(args)
            .current_dir(cwd)
            .env_clear()
            .env("HOME", dir)
            .env("PATH", SYSTEM_PATH)
            .env("JJ_CONFIG", &config)
            .env("JJ_USER", "Kiki Test")
            .env("JJ_EMAIL", "test@kiki.invalid")
            .env("JJ_TIMESTAMP", "2026-12-01T00:00:00Z")
            .env("JJ_OP_TIMESTAMP", "2026-12-01T00:00:00Z")
            .env("JJ_OP_HOSTNAME", "kiki-test")
            .env("JJ_OP_USERNAME", "kiki-test")
            .env("JJ_RANDOMNESS_SEED", seed.to_string())
            .output()
            .expect("run jj");
        assert!(
            output.status.success(),
            "jj {args:?} failed while building the template: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    };
    let origin = dir.join("origin.git");
    let status = Command::new("/usr/bin/git")
        .args(["init", "--quiet", "--bare", "--initial-branch=main"])
        .arg(&origin)
        .env_clear()
        .env("HOME", dir)
        .status()
        .expect("run git");
    assert!(status.success(), "git init --bare failed");

    let repo = dir.join("repo");
    jj(dir, &["git", "init", "--colocate", "repo"]);
    std::fs::create_dir_all(repo.join("src")).unwrap();
    std::fs::write(repo.join("README.md"), "# app\n").unwrap();
    std::fs::write(repo.join("src/app.txt"), "one\ntwo\nthree\n").unwrap();
    jj(&repo, &["commit", "-m", "T0: start the app"]);
    jj(&repo, &["bookmark", "create", "main", "-r", "@-"]);
    jj(
        &repo,
        &[
            "git",
            "remote",
            "add",
            "origin",
            &origin.display().to_string(),
        ],
    );
    jj(&repo, &["bookmark", "track", "main", "--remote", "origin"]);
    jj(&repo, &["git", "push", "--bookmark", "main"]);
}

/// Copies a folder, keeping links as links and each file's permissions.
fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let (source, target) = (entry.path(), to.join(entry.file_name()));
        let kind = entry.file_type().unwrap();
        if kind.is_symlink() {
            std::os::unix::fs::symlink(std::fs::read_link(&source).unwrap(), &target).unwrap();
        } else if kind.is_dir() {
            copy_tree(&source, &target);
        } else {
            std::fs::copy(&source, &target).unwrap();
        }
    }
}

/// A value that names places in a test home, such as a repo's folder. When
/// [`Home::prepared`] copies a home, it moves each such value to name the
/// same place in the copy.
pub trait InHome: Clone + Send + Sync + 'static {
    /// This value, with each path under `from` moved under `to`.
    fn moved(&self, from: &Path, to: &Path) -> Self;
}

impl InHome for PathBuf {
    fn moved(&self, from: &Path, to: &Path) -> Self {
        match self.strip_prefix(from) {
            Ok(rest) => to.join(rest),
            Err(_) => self.clone(),
        }
    }
}

/// Ids, commits, and other words stay as they are.
impl InHome for String {
    fn moved(&self, _from: &Path, _to: &Path) -> Self {
        self.clone()
    }
}

impl InHome for Thread {
    fn moved(&self, from: &Path, to: &Path) -> Self {
        Thread {
            id: self.id.clone(),
            slug: self.slug.clone(),
            workspace: self.workspace.moved(from, to),
        }
    }
}

macro_rules! in_home_tuple {
    ($($name:ident),+) => {
        impl<$($name: InHome),+> InHome for ($($name,)+) {
            #[allow(non_snake_case)]
            fn moved(&self, from: &Path, to: &Path) -> Self {
                let ($($name,)+) = self;
                ($($name.moved(from, to),)+)
            }
        }
    };
}
in_home_tuple!(A);
in_home_tuple!(A, B);
in_home_tuple!(A, B, C);
in_home_tuple!(A, B, C, D);
in_home_tuple!(A, B, C, D, E);
in_home_tuple!(A, B, C, D, E, F);

/// A home that [`Home::prepared`] built, kept as a pattern to copy, and
/// what its recipe returned.
struct Prepared {
    home: PathBuf,
    /// Where `build` ran. The files and the result name this folder.
    built_at: PathBuf,
    value: Box<dyn std::any::Any + Send + Sync>,
}

impl Home {
    /// A home that `build` prepared, such as a repo with two threads, and
    /// what `build` returned. `name` names the recipe.
    ///
    /// The first test to ask runs `build` and keeps that home as a
    /// pattern. Every test gets its own copy, made with clones on APFS
    /// (Apple's disk format), which share the pattern's disk blocks until one is written. That is
    /// much cheaper than running jj again: jj writes many small files, and
    /// with many tests at once those writes queue up on this Mac. The idea
    /// is like gitoxide's test fixtures, which run a setup script once and
    /// reuse its result.
    /// gix-testtools: https://docs.rs/gix-testtools
    ///
    /// A copy holds the same files, ids, and fake clock as the pattern, so
    /// a test sees what a fresh `build` would give. Only the home folder's
    /// name differs. The copy rewrites it where kiki and Git keep paths:
    /// kiki's database, each repo's `.git/config`, and the fakes' logs.
    /// jj's operation log still names the pattern's folders, in the command
    /// line it records for `jj workspace add`, because jj names each
    /// operation by a hash of its contents. Nothing reads those.
    ///
    /// `build` must start no program that outlives it, such as an agent or
    /// the fake Rex server: a copy cannot take one over. So it fails if
    /// the fakes logged any start.
    pub fn prepared<T: InHome>(name: &str, build: impl FnOnce(&Home) -> T) -> (Home, T) {
        type Patterns =
            std::sync::Mutex<std::collections::HashMap<String, std::sync::Arc<OnceLock<Prepared>>>>;
        static PATTERNS: OnceLock<Patterns> = OnceLock::new();
        let slot = PATTERNS
            .get_or_init(Default::default)
            .lock()
            .unwrap()
            .entry(name.to_string())
            .or_default()
            .clone();
        let pattern = slot.get_or_init(|| {
            let home = Home::new();
            let value = build(&home);
            for log in [
                home.layout.rex().join("starts.jsonl"),
                home.layout.rex().join("blocks.jsonl"),
                home.layout.watch().join("starts.jsonl"),
                home.layout.harness().join("log.jsonl"),
            ] {
                assert!(
                    !log.exists(),
                    "the recipe {name} started a program ({}), so its home cannot be copied",
                    log.display()
                );
            }
            // Move the folder to a place of its own, so it outlives the
            // `Home`, which would delete it.
            let kept = run_folder().join("prepared").join(name);
            let built_at = home.path().to_path_buf();
            std::fs::rename(&built_at, &kept).expect("keep the prepared home");
            Prepared {
                home: kept,
                built_at,
                value: Box::new(value),
            }
        });
        let value = pattern
            .value
            .downcast_ref::<T>()
            .expect("one recipe name with one result type");

        let dir = tempfile::Builder::new()
            .prefix("k")
            .rand_bytes(4)
            .tempdir_in(short_base())
            .expect("create a temporary home folder");
        std::fs::remove_dir(dir.path()).unwrap();
        copy_tree(&pattern.home, dir.path());
        let home = Home {
            layout: Layout::for_home(dir.path()),
            dir,
        };
        // A path may be stored as given or with links resolved, such as
        // `/tmp` against `/private/tmp`. Both spellings move. Homes sit
        // side by side, so the folder above resolves the same for both.
        let resolved = |path: &Path| -> PathBuf {
            let parent = std::fs::canonicalize(path.parent().unwrap()).unwrap();
            parent.join(path.file_name().unwrap())
        };
        let mut moves = vec![(pattern.built_at.clone(), home.path().to_path_buf())];
        let (from, to) = (resolved(&pattern.built_at), resolved(home.path()));
        if from != pattern.built_at {
            moves.push((from, to));
        }
        home.rewrite_paths(&moves);
        let value = moves
            .iter()
            .fold(value.clone(), |value, (from, to)| value.moved(from, to));
        (home, value)
    }

    /// A home with the repo `app` registered and one thread, `slug`, as
    /// [`Home::add_thread`] leaves it. It is [prepared](Home::prepared) once
    /// for each `slug`. Returns the home, the repo's folder with links
    /// resolved, the repo's id, and the thread.
    pub fn app_with_thread(slug: &str) -> (Home, PathBuf, String, Thread) {
        let (home, (repo, repo_id, thread)) = Home::prepared(&format!("app-with-{slug}"), |home| {
            let repo = std::fs::canonicalize(home.repo("app")).unwrap();
            let repo_id = home.register(&repo);
            let thread = home.add_thread(&repo, &repo_id, slug);
            (repo, repo_id, thread)
        });
        (home, repo, repo_id, thread)
    }

    /// Rewrites each `(from, to)` folder in the places a copied home keeps
    /// paths. See [`Home::prepared`].
    fn rewrite_paths(&self, moves: &[(PathBuf, PathBuf)]) {
        let swap = |text: &str| -> String {
            moves.iter().fold(text.to_string(), |text, (from, to)| {
                text.replace(from.to_str().unwrap(), to.to_str().unwrap())
            })
        };
        if self.database().exists() {
            self.write_db(|tx| {
                let tables: Vec<String> = tx
                    .prepare("SELECT name FROM sqlite_master WHERE type = 'table'")
                    .unwrap()
                    .query_map([], |row| row.get(0))
                    .unwrap()
                    .collect::<Result<_, _>>()
                    .unwrap();
                for table in tables {
                    let columns: Vec<String> = tx
                        .prepare(&format!("SELECT name FROM pragma_table_info('{table}')"))
                        .unwrap()
                        .query_map([], |row| row.get(0))
                        .unwrap()
                        .collect::<Result<_, _>>()
                        .unwrap();
                    for column in columns {
                        for (from, to) in moves {
                            tx.execute(
                                &format!(
                                    "UPDATE \"{table}\" SET \"{column}\" = replace(\"{column}\", ?1, ?2)
                                     WHERE typeof(\"{column}\") = 'text' AND instr(\"{column}\", ?1) > 0"
                                ),
                                rusqlite::params![from.to_str().unwrap(), to.to_str().unwrap()],
                            )
                            .unwrap();
                        }
                    }
                }
            });
        }
        let mut texts: Vec<PathBuf> = Vec::new();
        for entry in std::fs::read_dir(self.path()).unwrap() {
            let config = entry.unwrap().path().join(".git/config");
            if config.is_file() {
                texts.push(config);
            }
        }
        let fakes = self.layout.root.clone();
        let mut folders = vec![fakes];
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(&folder).into_iter().flatten() {
                let path = entry.unwrap().path();
                if path.is_dir() && !path.is_symlink() {
                    folders.push(path);
                } else if path.extension().is_some_and(|ext| ext == "jsonl") {
                    texts.push(path);
                }
            }
        }
        for path in texts {
            let text = std::fs::read_to_string(&path).unwrap();
            let moved = swap(&text);
            if moved != text {
                std::fs::write(&path, moved).unwrap();
            }
        }
    }
}

/// This test program's own folder, `kiki-run-<process id>`, next to the
/// test homes. It holds the homes that [`Home::prepared`] built, in
/// `prepared/`, and the homes of finished tests, in `trash/`.
///
/// A home has a few hundred files. Deleting them while other tests write
/// their own slowed the whole suite, so a finished test moves its home to
/// `trash/` with one rename instead. The first call starts a helper that
/// waits for this program to end. Then it deletes the folder, and any that
/// earlier runs left when they were stopped before their helper ran.
/// The helper has a process group of its own, so pressing Ctrl-C to stop
/// the tests does not stop it. It runs at macOS's background priority, so
/// if you start the tests again at once, their writes come first.
/// taskpolicy: https://keith.github.io/xcode-man-pages/taskpolicy.8.html
fn run_folder() -> &'static Path {
    static FOLDER: OnceLock<PathBuf> = OnceLock::new();
    FOLDER.get_or_init(|| {
        let base = short_base();
        let mine = base.join(format!("kiki-run-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&mine);
        std::fs::create_dir_all(mine.join("prepared")).unwrap();
        std::fs::create_dir_all(mine.join("trash")).unwrap();
        const CLEAN_UP: &str = r#"
            while kill -0 "$1" 2>/dev/null; do sleep 1; done
            for dir in "$2"/kiki-run-*; do
                pid=${dir##*-}
                kill -0 "$pid" 2>/dev/null || rm -rf "$dir"
            done
        "#;
        use std::os::unix::process::CommandExt;
        // Without `taskpolicy`, the helper runs at normal priority.
        for launcher in [&["/usr/sbin/taskpolicy", "-b", "/bin/sh"][..], &["/bin/sh"]] {
            let started = Command::new(launcher[0])
                .args(&launcher[1..])
                .args(["-c", CLEAN_UP, "kiki-clean-up"])
                .arg(std::process::id().to_string())
                .arg(&base)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .process_group(0)
                .spawn();
            if started.is_ok() {
                break;
            }
        }
        mine
    })
}

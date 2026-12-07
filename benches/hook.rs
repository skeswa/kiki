//! Measures how long `kk hook` takes when it has nothing to do, and compares
//! it with the budget in
//! `docs/reference/book/13-architecture/crates.md#time-budgets`:
//! 100 ms at the median and 300 ms at the 95th percentile.
//!
//! Run it with `mise run bench:hook`. Cargo builds the shipped `kk` with
//! release settings first. The program then makes a scratch home folder and
//! jj repository under `TMPDIR`, runs `kk hook Stop` there 40 times, and
//! prints the times. It ends with code 1 if either budget is missed.
//!
//! For comparison it also times two other programs 40 times: `/usr/bin/true`,
//! which shows what starting any program costs here, and
//! `jj op log -n1 --ignore-working-copy`, the jj read that the book measured
//! on 2026-11-30.
//!
//! This is a measurement, not a test, so it uses the real clock and the
//! real jj from `PATH`. It never touches your real home folder.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const RUNS: usize = 40;
const MEDIAN_BUDGET: Duration = Duration::from_millis(100);
const P95_BUDGET: Duration = Duration::from_millis(300);
const KK: &str = env!("CARGO_BIN_EXE_kk");

fn main() {
    let jj = find_on_path("jj").expect("jj is on PATH; run this with `mise run bench:hook`");
    let home = tempfile::Builder::new()
        .prefix("kiki-hook-bench-")
        .tempdir()
        .expect("make a scratch home folder");
    let scratch = Scratch::new(home.path(), &jj);
    let repo = scratch.make_repo();

    // The first command makes the state database, so every hook below
    // finds it at this build's schema version.
    scratch.run(Path::new(KK), &["ls"], home.path());

    let rows = [
        (
            "/usr/bin/true",
            scratch.time(Path::new("/usr/bin/true"), &[], &repo),
        ),
        (
            "jj op log -n1 --ignore-working-copy",
            scratch.time(&jj, &["op", "log", "-n1", "--ignore-working-copy"], &repo),
        ),
        (
            "kk hook Stop",
            scratch.time(Path::new(KK), &["hook", "Stop"], &repo),
        ),
    ];

    println!("{RUNS} runs each, in milliseconds, in a scratch jj repository.");
    println!("kk: {KK}");
    println!("jj: {}", version(&jj));
    println!();
    println!("| Program | Fastest | Median | 95th percentile | Slowest |");
    println!("| --- | --- | --- | --- | --- |");
    for (name, times) in &rows {
        let s = Summary::of(times);
        println!(
            "| `{name}` | {} | {} | {} | {} |",
            ms(s.fastest),
            ms(s.median),
            ms(s.p95),
            ms(s.slowest)
        );
    }

    let hook = Summary::of(&rows[2].1);
    println!();
    let median_ok = hook.median <= MEDIAN_BUDGET;
    let p95_ok = hook.p95 <= P95_BUDGET;
    println!(
        "kk hook median {} ms against a budget of {} ms: {}",
        ms(hook.median),
        MEDIAN_BUDGET.as_millis(),
        if median_ok { "within" } else { "OVER" }
    );
    println!(
        "kk hook 95th percentile {} ms against a budget of {} ms: {}",
        ms(hook.p95),
        P95_BUDGET.as_millis(),
        if p95_ok { "within" } else { "OVER" }
    );
    if !(median_ok && p95_ok) {
        std::process::exit(1);
    }
}

/// A scratch home folder, and the environment every program here gets.
struct Scratch {
    home: PathBuf,
    path: String,
    jj_config: PathBuf,
}

impl Scratch {
    fn new(home: &Path, jj: &Path) -> Scratch {
        let jj_config = home.join("jj-config.toml");
        std::fs::write(
            &jj_config,
            "[user]\nname = \"Kiki Bench\"\nemail = \"bench@kiki.invalid\"\n\
             [ui]\npaginate = \"never\"\ncolor = \"never\"\n",
        )
        .unwrap();
        let jj_dir = jj.parent().unwrap().display();
        Scratch {
            home: home.to_path_buf(),
            path: format!("{jj_dir}:/usr/bin:/bin:/usr/sbin:/sbin"),
            jj_config,
        }
    }

    fn command(&self, program: &Path, args: &[&str], dir: &Path) -> Command {
        let mut command = Command::new(program);
        command
            .args(args)
            .current_dir(dir)
            .env_clear()
            .env("HOME", &self.home)
            .env("PATH", &self.path)
            .env("TMPDIR", &self.home)
            .env("JJ_CONFIG", &self.jj_config)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        command
    }

    /// Runs a program to the end and stops the benchmark if it fails.
    fn run(&self, program: &Path, args: &[&str], dir: &Path) {
        let output = self.command(program, args, dir).output().unwrap();
        assert!(
            output.status.success(),
            "{} {args:?} failed: {}",
            program.display(),
            String::from_utf8_lossy(&output.stderr)
        );
    }

    /// A colocated jj repository with one commit, like the tests' scratch
    /// repository.
    fn make_repo(&self) -> PathBuf {
        let jj = find_on_path("jj").unwrap();
        self.run(&jj, &["git", "init", "--colocate", "repo"], &self.home);
        let repo = self.home.join("repo");
        std::fs::write(repo.join("README.md"), "# app\n").unwrap();
        self.run(&jj, &["commit", "-m", "Start the app"], &repo);
        repo
    }

    /// Runs a program `RUNS` times, one after another, and returns how long
    /// each run took from start to end.
    fn time(&self, program: &Path, args: &[&str], dir: &Path) -> Vec<Duration> {
        (0..RUNS)
            .map(|_| {
                let mut command = self.command(program, args, dir);
                let started = Instant::now();
                let output = command.output().unwrap();
                let took = started.elapsed();
                assert!(
                    output.status.success(),
                    "{} failed: {}",
                    program.display(),
                    String::from_utf8_lossy(&output.stderr)
                );
                took
            })
            .collect()
    }
}

struct Summary {
    fastest: Duration,
    median: Duration,
    p95: Duration,
    slowest: Duration,
}

impl Summary {
    fn of(times: &[Duration]) -> Summary {
        let mut sorted = times.to_vec();
        sorted.sort();
        let n = sorted.len();
        // With an even count, the median is the mean of the two middle runs.
        let median = (sorted[n / 2 - 1] + sorted[n / 2]) / 2;
        // The "nearest rank" 95th percentile: the run that 95 out of 100
        // are no slower than. With 40 runs it is the 38th fastest.
        // nearest rank: https://en.wikipedia.org/wiki/Percentile#The_nearest-rank_method
        let rank = (n * 95).div_ceil(100);
        Summary {
            fastest: sorted[0],
            median,
            p95: sorted[rank - 1],
            slowest: sorted[n - 1],
        }
    }
}

fn ms(duration: Duration) -> String {
    format!("{:.1}", duration.as_secs_f64() * 1000.0)
}

fn version(jj: &Path) -> String {
    Command::new(jj)
        .arg("--version")
        .output()
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_string())
        .unwrap_or_default()
}

fn find_on_path(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join(name))
        .find(|candidate| candidate.is_file())
}

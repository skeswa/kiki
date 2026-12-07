//! The `kk` program. It only hands off to the library, where the real work is.

fn main() -> std::process::ExitCode {
    kiki::cli::main()
}

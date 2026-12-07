//! Stop points, for crash tests.
//!
//! A crash test starts `kk-test` with a named stop point, such as
//! `update.move:before`. When the program reaches it, it kills itself at
//! once, with no cleanup. The next command must then finish or undo the
//! work. See `docs/reference/book/14-testing.md#crash-tests`.
//!
//! Name each point `<action>.<step>:before` (the step is saved, its effect
//! has not happened) or `<action>.<step>:after` (the effect happened, its
//! result is not saved).

/// Where the program may be told to die.
pub trait StopPoints: Send + Sync {
    /// Called at a named point. The shipped `kk` does nothing here.
    fn reached(&self, point: &str);
}

/// The shipped `kk`'s stop points: none.
pub struct NoStops;

impl StopPoints for NoStops {
    fn reached(&self, _point: &str) {}
}

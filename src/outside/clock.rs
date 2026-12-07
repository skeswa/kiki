//! The time of day.
//!
//! Every rule that waits, such as "delete the trash after 7 days", asks this
//! clock instead of the system. Then a test can move time forward and never
//! has to sleep (`docs/reference/book/14-testing.md#speed-rules`).

use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// A source of the current time.
pub trait Clock: Send + Sync {
    /// Whole milliseconds since 1970, in UTC, as the schema stores times.
    fn now_ms(&self) -> i64;

    /// The longest real pause a waiter may take before it reads this clock
    /// again. The system clock moves by itself, so a waiter may sleep the
    /// whole wait (`None`). A test clock jumps only when the test moves it,
    /// so a waiter must look again often.
    fn recheck_every(&self) -> Option<Duration> {
        None
    }

    /// Says that this program now waits until `until_ms` for `why`, such
    /// as `burst`, or that it no longer waits (`None`). The system clock
    /// ignores it. A test clock writes it down, so the test knows when it
    /// may move time forward, like a referee who waits for both players to
    /// be ready.
    fn waiting(&self, _why: &str, _until_ms: Option<i64>) {}
}

/// The system's clock.
pub struct SystemClock;

impl Clock for SystemClock {
    fn now_ms(&self) -> i64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_millis() as i64)
    }
}

/// Formats a time as `2026-11-30T14:05:00Z`, the form that `--json` output
/// uses (`docs/reference/book/09-commands.md#output-for-scripts`).
pub fn utc_text(ms: i64) -> String {
    let seconds = ms.div_euclid(1000);
    let (days, rest) = (seconds.div_euclid(86_400), seconds.rem_euclid(86_400));
    let (year, month, day) = civil_from_days(days);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

/// Turns a count of days since 1970-01-01 into a calendar date.
///
/// This is Howard Hinnant's well-known `civil_from_days`. It counts years
/// from March, so that the leap day falls at the end of a year.
/// https://howardhinnant.github.io/date_algorithms.html#civil_from_days
fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

/// Formats a time as `14:02`, in this Mac's own time zone, for people.
/// The zone comes from the system, or from `TZ` if it is set.
pub fn local_clock_text(ms: i64) -> String {
    let seconds = ms.div_euclid(1000) as libc::time_t;
    // SAFETY: `localtime_r` only fills in the `tm` it is given.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    let filled = unsafe { !libc::localtime_r(&seconds, &mut tm).is_null() };
    if !filled {
        return utc_text(ms)[11..16].to_string();
    }
    format!("{:02}:{:02}", tm.tm_hour, tm.tm_min)
}

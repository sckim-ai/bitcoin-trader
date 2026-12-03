//! File-backed logging for live cycle events. Writes are append-only, one
//! file per KST day, located alongside the SQLite DB so users find logs
//! and DB in the same directory.
//!
//! Why a custom logger instead of `tracing` / `log`:
//!   - The volume is tiny (≤ ~50 lines per real cycle, one cycle per hour)
//!   - We want logs to coexist with stderr so the dev console
//!     still shows everything in real time
//!   - No cross-crate sharing or log levels needed yet
//!
//! Macro:
//!   live_log!("[real cycle] session={} sim={}", session.id, sim);
//! → writes to stderr AND to logs/live_<YYYY-MM-DD>.log with the SAME
//! KST timestamp prefix (`HH:MM:SS.mmm KST `). Failures to write the file
//! are silent (logs are best-effort — we never want logging to break the
//! trade loop).

use chrono::{DateTime, Duration, Utc};
use std::fs::{create_dir_all, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use tokio::sync::broadcast;

static LOG_DIR: OnceLock<PathBuf> = OnceLock::new();
/// Live-log broadcast channel for the UI stream. `None` until the Tauri
/// setup phase calls `init_log_broadcast`. Capacity 256 — older lines drop
/// when the receiver lags. Drop is fine: the file is the durable record.
static LOG_TX: OnceLock<broadcast::Sender<String>> = OnceLock::new();

/// Initialise the live-log broadcast channel and return a receiver. Call
/// once during Tauri setup; subsequent calls are no-ops on the sender side
/// but still return a fresh receiver subscribed to the original channel.
pub fn init_log_broadcast() -> broadcast::Receiver<String> {
    if let Some(tx) = LOG_TX.get() {
        return tx.subscribe();
    }
    let (tx, rx) = broadcast::channel(256);
    let _ = LOG_TX.set(tx);
    rx
}

/// Resolve the logs directory once. Mirrors the local DB path (LOCALAPPDATA
/// on Windows) and creates `logs/` if missing. Returns None if even directory
/// creation fails — caller should silently no-op.
fn log_dir() -> Option<&'static PathBuf> {
    if let Some(p) = LOG_DIR.get() {
        return Some(p);
    }
    let base = dirs_next::data_local_dir()
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_default());
    let dir = base.join("bitcoin-trader").join("logs");
    if create_dir_all(&dir).is_err() {
        return None;
    }
    let _ = LOG_DIR.set(dir);
    LOG_DIR.get()
}

/// Build the KST timestamp prefix shared by stderr and file output. Single
/// source so the same wallclock value lands in both sinks. KST is the
/// project's user-facing timezone (Manual + UI display all KST).
fn kst_stamp() -> String {
    let kst = Utc::now() + Duration::hours(9);
    kst.format("%H:%M:%S%.3f KST").to_string()
}

/// Write to stderr AND append to today's log file with a single shared KST
/// timestamp prefix. Best-effort file write. Drop-in replacement for
/// `eprintln!` — same `format!`-style args via the `live_log!` macro.
pub fn write_with_stamp(msg: &str) {
    let stamp = kst_stamp();
    let line = format!("{} {}", stamp, msg);
    eprintln!("{}", line);

    let Some(dir) = log_dir() else { return; };
    // Filename uses KST date so ymd matches Asia/Seoul midnight rollovers,
    // matching how the user thinks about "today's log".
    let kst = Utc::now() + Duration::hours(9);
    let file_name = format!("live_{}.log", kst.format("%Y-%m-%d"));
    let path = dir.join(file_name);
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(f, "{}", line);
    }

    // Best-effort UI broadcast. Errors (no receivers, channel closed) are
    // intentionally swallowed — the file is the durable record.
    if let Some(tx) = LOG_TX.get() {
        let _ = tx.send(line);
    }
}

/// How far back `read_recent_lines` walks day-files looking for `limit` lines.
/// Bounded so one panel mount can't turn into a full scan of a long archive;
/// generous enough that an app left off over a holiday still restores context.
const MAX_LOOKBACK_DAYS: i64 = 30;

/// Read the most recent `limit` lines for UI seeding, oldest first. Walks back
/// from today's KST file, prepending older day-files until `limit` lines are
/// collected or `MAX_LOOKBACK_DAYS` is exhausted. Gaps are skipped, so days the
/// app never ran cost nothing — the panel restores real context after any
/// outage, not just a restart across KST midnight.
///
/// This exists because `LOG_TX` is a broadcast channel — a late subscriber
/// (page re-mount, app restart) receives nothing that was sent before it
/// subscribed. The file is the durable record, so the UI seeds from here and
/// then attaches to the live stream.
///
/// Best-effort: missing or unreadable files contribute no lines.
pub fn read_recent_lines(limit: usize) -> Vec<String> {
    let Some(dir) = log_dir() else { return Vec::new(); };
    collect_tail(dir, Utc::now() + Duration::hours(9), limit)
}

/// Day-walk itself, with the directory and "now" injected so it can be tested
/// without touching LOCALAPPDATA or the real clock.
fn collect_tail(dir: &Path, now_kst: DateTime<Utc>, limit: usize) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();

    for days_ago in 0..MAX_LOOKBACK_DAYS {
        if lines.len() >= limit {
            break;
        }
        let day = now_kst - Duration::days(days_ago);
        let path = dir.join(format!("live_{}.log", day.format("%Y-%m-%d")));
        let Ok(text) = std::fs::read_to_string(&path) else { continue };
        let mut day_lines: Vec<String> = text.lines().map(str::to_string).collect();
        if day_lines.is_empty() {
            continue;
        }
        // Each line carries only "HH:MM:SS.mmm KST", so a restored buffer that
        // spans days would read as if it all happened today. Head every file
        // with its date; the header costs one slot so the budget stays honest.
        // (LiveLogPanel's classifyLine has no prefix for it → renders as INFO.)
        let need = limit - lines.len();
        if day_lines.len() + 1 > need {
            day_lines.drain(..day_lines.len() + 1 - need);
        }
        day_lines.insert(0, format!("──────── {} ────────", day.format("%Y-%m-%d")));
        day_lines.extend(lines);
        lines = day_lines;
    }
    lines
}

/// Write to stderr AND append to today's log file. Drop-in replacement for
/// `eprintln!` — same `format!`-style args. Use for any line that should
/// survive past the dev console for post-mortem analysis.
#[macro_export]
macro_rules! live_log {
    ($($arg:tt)*) => {{
        let __msg = format!($($arg)*);
        $crate::core::file_logger::write_with_stamp(&__msg);
    }};
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    /// `now` for every case below — 2026-09-18 09:00 KST-as-naive, matching
    /// what `read_recent_lines` passes (Utc::now() + 9h).
    fn now() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 9, 18, 9, 0, 0).unwrap()
    }

    /// Write `count` numbered lines into `live_<date>.log`.
    fn write_day(dir: &Path, date: &str, count: usize) {
        let body: String = (0..count)
            .map(|i| format!("{date} line {i}\n"))
            .collect();
        std::fs::write(dir.join(format!("live_{date}.log")), body).unwrap();
    }

    /// A restored buffer can span days, but each line carries only a clock
    /// time — so every included day-file must be headed by its date.
    fn is_header_for(line: &str, date: &str) -> bool {
        line.starts_with('\u{2500}') && line.contains(date)
    }

    #[test]
    fn reads_todays_tail_when_it_covers_the_limit() {
        let tmp = tempfile::tempdir().unwrap();
        write_day(tmp.path(), "2026-09-18", 10);
        let lines = collect_tail(tmp.path(), now(), 4);
        // Budget of 4 = one date header + the last 3 lines of the day.
        assert_eq!(lines.len(), 4);
        assert!(is_header_for(&lines[0], "2026-09-18"));
        assert_eq!(lines[1], "2026-09-18 line 7");
        assert_eq!(lines[3], "2026-09-18 line 9");
    }

    #[test]
    fn prepends_older_days_until_limit_is_met() {
        let tmp = tempfile::tempdir().unwrap();
        write_day(tmp.path(), "2026-09-18", 2);
        write_day(tmp.path(), "2026-09-17", 2);
        let lines = collect_tail(tmp.path(), now(), 6);
        // Chronological across the day boundary, each day behind its header.
        assert_eq!(lines.len(), 6);
        assert!(is_header_for(&lines[0], "2026-09-17"));
        assert_eq!(lines[1], "2026-09-17 line 0");
        assert!(is_header_for(&lines[3], "2026-09-18"));
        assert_eq!(lines[4], "2026-09-18 line 0");
    }

    /// The regression this module exists for: the app was off for days, so
    /// today's and yesterday's files don't exist at all. The old two-file
    /// lookback returned nothing; the day-walk must skip the gap and restore
    /// from the newest files that do exist.
    #[test]
    fn skips_missing_days_and_restores_from_older_files() {
        let tmp = tempfile::tempdir().unwrap();
        write_day(tmp.path(), "2026-09-16", 3);
        write_day(tmp.path(), "2026-09-14", 3);
        let lines = collect_tail(tmp.path(), now(), 200);
        // 2 headers + 3 + 3 — both surviving day-files, oldest first.
        assert_eq!(lines.len(), 8);
        assert!(is_header_for(&lines[0], "2026-09-14"));
        assert_eq!(lines[1], "2026-09-14 line 0");
        assert!(is_header_for(&lines[4], "2026-09-16"));
        assert_eq!(lines[7], "2026-09-16 line 2");
    }

    #[test]
    fn empty_day_file_contributes_no_header() {
        let tmp = tempfile::tempdir().unwrap();
        write_day(tmp.path(), "2026-09-18", 0);
        write_day(tmp.path(), "2026-09-17", 1);
        let lines = collect_tail(tmp.path(), now(), 200);
        assert_eq!(lines.len(), 2, "only 09-17 should appear, with its header");
        assert!(is_header_for(&lines[0], "2026-09-17"));
    }

    #[test]
    fn stops_at_the_lookback_horizon() {
        let tmp = tempfile::tempdir().unwrap();
        // 31 days back — one day beyond MAX_LOOKBACK_DAYS (= 30, i.e. the
        // walk covers 09-18 back through 08-20).
        write_day(tmp.path(), "2026-08-18", 5);
        assert!(collect_tail(tmp.path(), now(), 200).is_empty());
    }

    #[test]
    fn empty_dir_yields_no_lines() {
        let tmp = tempfile::tempdir().unwrap();
        assert!(collect_tail(tmp.path(), now(), 200).is_empty());
    }
}

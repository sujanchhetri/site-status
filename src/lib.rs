//! Shared pieces for the two binaries:
//!
//! * `site-status` (src/main.rs): reads `data/sites.toml` + `data/history/*.json`
//!   and writes `index.html`.
//! * `probe` (src/bin/probe.rs): checks every site and appends to the history files.

use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

pub const SITES: &str = "data/sites.toml";
pub const HISTORY_DIR: &str = "data/history";

/// Daily summaries older than this are dropped.
pub const KEEP_DAYS: i64 = 90;
/// Raw checks are kept for today and yesterday (UTC); anything older is rolled
/// into a daily summary so the repository stays small.
pub const RAW_DAYS: i64 = 2;
/// A check slower than this counts as "slow" on the page (still up).
pub const SLOW_MS: u32 = 3000;

// ---------------------------------------------------------------- config

#[derive(Deserialize)]
pub struct SiteFile {
    pub site: Vec<Site>,
}

#[derive(Deserialize, Clone)]
pub struct Site {
    /// Stable id, used for the history file name: data/history/<id>.json
    pub id: String,
    pub name: String,
    pub url: String,
    pub group: String,
    /// Short line shown under the name.
    #[serde(default)]
    pub note: String,
    /// Check the TLS certificate's expiry. Defaults to true for custom domains
    /// and false for *.github.io (GitHub renews that certificate itself).
    pub tls: Option<bool>,
}

impl Site {
    pub fn host(&self) -> &str {
        let rest = self.url.strip_prefix("https://").unwrap_or(&self.url);
        rest.split(['/', ':', '?', '#']).next().unwrap_or(rest)
    }
    pub fn checks_tls(&self) -> bool {
        self.tls.unwrap_or_else(|| !self.host().ends_with(".github.io"))
    }
    pub fn history_path(&self, dir: &Path) -> PathBuf {
        dir.join(format!("{}.json", self.id))
    }
}

pub fn load_sites(path: &str) -> Result<Vec<Site>, String> {
    let raw = fs::read_to_string(path).map_err(|e| format!("can't read {path}: {e}"))?;
    let file: SiteFile = toml::from_str(&raw).map_err(|e| format!("{path} has an error:\n{e}"))?;
    let mut errors = Vec::new();
    let mut ids = HashSet::new();
    let mut urls = HashSet::new();
    if file.site.is_empty() {
        errors.push("there are no [[site]] entries".to_string());
    }
    for s in &file.site {
        if s.id.is_empty() || !s.id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-') {
            errors.push(format!("id {:?} must use lowercase letters, digits and '-'", s.id));
        }
        if !ids.insert(s.id.as_str()) {
            errors.push(format!("id {:?} is used twice", s.id));
        }
        if !s.url.starts_with("https://") || s.host().is_empty() || s.host().contains(' ') {
            errors.push(format!("{}: url {:?} must be a full https:// address", s.id, s.url));
        }
        if !urls.insert(s.url.trim_end_matches('/')) {
            errors.push(format!("{}: url {:?} is listed twice", s.id, s.url));
        }
        for (f, v) in [("name", &s.name), ("group", &s.group)] {
            if v.trim().is_empty() {
                errors.push(format!("{}: {f} is empty", s.id));
            }
        }
    }
    if errors.is_empty() {
        Ok(file.site)
    } else {
        Err(format!("{path} needs fixing:\n  • {}", errors.join("\n  • ")))
    }
}

// ---------------------------------------------------------------- history

/// One probe result.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Check {
    /// Unix seconds (UTC).
    pub t: i64,
    pub ok: bool,
    /// HTTP status; 0 when the request never got a response.
    #[serde(default)]
    pub status: u16,
    /// Time to fetch the page, in milliseconds.
    #[serde(default)]
    pub ms: u32,
    /// Why it failed (timeout, DNS, TLS, HTTP 503…).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub err: Option<String>,
}

/// Raw checks for one UTC day, rolled up.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Day {
    /// YYYY-MM-DD (UTC)
    pub date: String,
    pub checks: u32,
    pub ok: u32,
    /// Mean response time of successful checks, ms.
    pub avg_ms: u32,
    pub min_ms: u32,
    pub max_ms: u32,
}

/// A run of consecutive failed checks.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Incident {
    /// First failed check (unix seconds).
    pub start: i64,
    /// First successful check afterwards; None while still failing.
    pub end: Option<i64>,
    /// Last failed check seen.
    pub last: i64,
    pub checks: u32,
    pub reason: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Tls {
    /// Certificate notAfter (unix seconds).
    pub expires: i64,
    /// When we last read it.
    pub checked: i64,
    #[serde(default)]
    pub issuer: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct History {
    pub id: String,
    pub url: String,
    /// Shown while the file has no checks; the probe removes it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    #[serde(default)]
    pub checks: Vec<Check>,
    #[serde(default)]
    pub days: Vec<Day>,
    #[serde(default)]
    pub incidents: Vec<Incident>,
    #[serde(default)]
    pub tls: Option<Tls>,
}

impl History {
    pub fn empty(site: &Site) -> History {
        History {
            id: site.id.clone(),
            url: site.url.clone(),
            note: Some("No checks yet. The probe workflow fills this file every 15 minutes.".into()),
            ..History::default()
        }
    }

    /// Reads a history file. A missing file is fine (no data yet); a broken one is an error.
    pub fn load(site: &Site, dir: &Path) -> Result<History, String> {
        let path = site.history_path(dir);
        match fs::read_to_string(&path) {
            Ok(raw) => {
                let mut h: History =
                    serde_json::from_str(&raw).map_err(|e| format!("{} is not valid history JSON: {e}", path.display()))?;
                h.checks.sort_by_key(|c| c.t);
                h.days.sort_by(|a, b| a.date.cmp(&b.date));
                h.incidents.sort_by_key(|i| i.start);
                Ok(h)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(History::empty(site)),
            Err(e) => Err(format!("can't read {}: {e}", path.display())),
        }
    }

    pub fn last_check(&self) -> Option<&Check> {
        self.checks.last()
    }

    pub fn latest_t(&self) -> Option<i64> {
        self.checks.last().map(|c| c.t)
    }
}

/// Pretty JSON with a trailing newline, so diffs stay readable.
pub fn to_json(h: &History) -> String {
    let mut s = serde_json::to_string_pretty(h).expect("history serialises");
    s.push('\n');
    s
}

/// Roll a set of checks into one day summary.
pub fn summarise(date: String, checks: &[&Check]) -> Day {
    let ok: Vec<u32> = checks.iter().filter(|c| c.ok).map(|c| c.ms).collect();
    let avg = if ok.is_empty() { 0 } else { (ok.iter().map(|&m| m as u64).sum::<u64>() / ok.len() as u64) as u32 };
    Day {
        date,
        checks: checks.len() as u32,
        ok: ok.len() as u32,
        avg_ms: avg,
        min_ms: ok.iter().copied().min().unwrap_or(0),
        max_ms: ok.iter().copied().max().unwrap_or(0),
    }
}

/// Merge two summaries of the same day.
pub fn merge_day(a: &Day, b: &Day) -> Day {
    let ok = a.ok + b.ok;
    let avg = if ok == 0 { 0 } else { ((a.avg_ms as u64 * a.ok as u64 + b.avg_ms as u64 * b.ok as u64) / ok as u64) as u32 };
    let min = match (a.ok, b.ok) {
        (0, _) => b.min_ms,
        (_, 0) => a.min_ms,
        _ => a.min_ms.min(b.min_ms),
    };
    Day { date: a.date.clone(), checks: a.checks + b.checks, ok, avg_ms: avg, min_ms: min, max_ms: a.max_ms.max(b.max_ms) }
}

// ---------------------------------------------------------------- dates (UTC, no deps)

/// Days since 1970-01-01 for a civil date (Howard Hinnant's algorithm).
pub fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let m = m as i64;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

pub fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

pub fn day_index(t: i64) -> i64 {
    t.div_euclid(86_400)
}

pub fn date_of_day(day: i64) -> String {
    let (y, m, d) = civil_from_days(day);
    format!("{y:04}-{m:02}-{d:02}")
}

pub fn date_of(t: i64) -> String {
    date_of_day(day_index(t))
}

pub fn parse_date(s: &str) -> Option<i64> {
    let mut it = s.split('-');
    let y: i64 = it.next()?.parse().ok()?;
    let m: u32 = it.next()?.parse().ok()?;
    let d: u32 = it.next()?.parse().ok()?;
    if it.next().is_some() || !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    let day = days_from_civil(y, m, d);
    (date_of_day(day) == s).then_some(day)
}

/// 2026-12-14T21:30:00Z
pub fn iso(t: i64) -> String {
    let s = t.rem_euclid(86_400);
    format!("{}T{:02}:{:02}:{:02}Z", date_of(t), s / 3600, s % 3600 / 60, s % 60)
}

// ---------------------------------------------------------------- html

pub fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_round_trip() {
        for z in [-1000, 0, 1, 19_000, 20_436, 60_000] {
            let (y, m, d) = civil_from_days(z);
            assert_eq!(days_from_civil(y, m, d), z);
        }
        assert_eq!(date_of(0), "1970-01-01");
        assert_eq!(parse_date("2026-12-14").map(date_of_day).as_deref(), Some("2026-12-14"));
        assert_eq!(parse_date("2026-02-30"), None);
        assert_eq!(iso(86_399), "1970-01-01T23:59:59Z");
    }

    #[test]
    fn merge_days() {
        let a = Day { date: "x".into(), checks: 4, ok: 2, avg_ms: 100, min_ms: 50, max_ms: 150 };
        let b = Day { date: "x".into(), checks: 2, ok: 2, avg_ms: 400, min_ms: 300, max_ms: 500 };
        let m = merge_day(&a, &b);
        assert_eq!((m.checks, m.ok, m.avg_ms, m.min_ms, m.max_ms), (6, 4, 250, 50, 500));
    }
}

//! Builds `index.html` from `data/sites.toml`, `data/history/*.json` and
//! `templates/page.html`.
//!
//!     cargo run --release            # build index.html
//!     cargo run --release -- --check # fail if index.html is out of date (CI)
//!
//! The output depends only on the data files, never on the clock: every
//! "N days ago" is measured from the newest check in the history. That keeps
//! `--check` stable, and the page's TypeScript turns times into live
//! "x min ago" labels in the browser.

use site_status::*;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::Path;
use std::{env, fs, process};

const TEMPLATE: &str = "templates/page.html";
const OUTPUT: &str = "index.html";
const REPO: &str = "https://github.com/sujanchhetri/site-status";
/// Bars shown per site.
const BAR_DAYS: i64 = 90;
/// Sparkline window, hours.
const SPARK_HOURS: i64 = 48;
/// Certificate chip turns amber under this many days…
const TLS_WARN: i64 = 21;
/// …and red under this.
const TLS_CRIT: i64 = 7;
/// Incidents listed on the page.
const MAX_INCIDENTS: usize = 25;

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Up,
    Slow,
    Down,
    None,
}

impl State {
    fn slug(self) -> &'static str {
        match self {
            State::Up => "up",
            State::Slow => "slow",
            State::Down => "down",
            State::None => "none",
        }
    }
    fn label(self) -> &'static str {
        match self {
            State::Up => "UP",
            State::Slow => "SLOW",
            State::Down => "DOWN",
            State::None => "NO DATA",
        }
    }
}

/// Totals for one day of one site.
#[derive(Default, Clone, Copy)]
struct Tally {
    checks: u32,
    ok: u32,
    ms_sum: u64,
}

impl Tally {
    fn add_day(&mut self, d: &Day) {
        self.checks += d.checks;
        self.ok += d.ok;
        self.ms_sum += d.avg_ms as u64 * d.ok as u64;
    }
    fn add_check(&mut self, c: &Check) {
        self.checks += 1;
        if c.ok {
            self.ok += 1;
            self.ms_sum += c.ms as u64;
        }
    }
    fn pct(self) -> Option<f64> {
        (self.checks > 0).then(|| self.ok as f64 * 100.0 / self.checks as f64)
    }
    fn avg(self) -> Option<u64> {
        (self.ok > 0).then(|| self.ms_sum / self.ok as u64)
    }
}

/// "99.95" — never rounds a partial outage up to 100.
fn pct_str(p: f64) -> String {
    if p >= 100.0 {
        "100".into()
    } else {
        let s = format!("{:.2}", (p * 100.0).floor() / 100.0);
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

fn bar_class(p: Option<f64>) -> &'static str {
    match p {
        None => "n",
        Some(p) if p >= 99.5 => "g",
        Some(p) if p >= 95.0 => "w",
        Some(_) => "r",
    }
}

fn duration(secs: i64) -> String {
    let m = (secs.max(0) + 59) / 60;
    match m {
        0..=59 => format!("{m} min"),
        60..=1439 if m % 60 == 0 => format!("{} h", m / 60),
        60..=1439 => format!("{} h {} min", m / 60, m % 60),
        _ => format!("{} d {} h", m / 1440, m % 1440 / 60),
    }
}

fn slug(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_matches('-').to_string()
}

/// FNV-1a, to give each build a short fingerprint the page can compare on refresh.
fn fingerprint(s: &str) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{h:016x}")
}

struct Row<'a> {
    site: &'a Site,
    h: History,
    state: State,
    total: Tally,
}

fn sparkline(h: &History, anchor: i64) -> String {
    let from = anchor - SPARK_HOURS * 3600;
    let pts: Vec<&Check> = h.checks.iter().filter(|c| c.t > from && c.t <= anchor).collect();
    let ok: Vec<&&Check> = pts.iter().filter(|c| c.ok).collect();
    if ok.len() < 2 {
        let msg = match ok.len() {
            0 => "collecting data".to_string(),
            _ => format!("1 sample · {} ms · collecting data", ok[0].ms),
        };
        return format!("<div class=\"spark empty\"><span class=\"blink\" aria-hidden=\"true\">▍</span>{msg}</div>");
    }
    const W: f64 = 240.0;
    const H: f64 = 44.0;
    let mut sorted: Vec<u32> = ok.iter().map(|c| c.ms).collect();
    sorted.sort_unstable();
    // Scale to the 95th percentile so one slow check doesn't flatten the line.
    let top = (sorted[(sorted.len() - 1) * 95 / 100].max(1) as f64 * 1.15).max(50.0);
    let x = |t: i64| (t - from) as f64 / (SPARK_HOURS * 3600) as f64 * W;
    let y = |ms: u32| H - 3.0 - (ms as f64 / top).min(1.0) * (H - 8.0);
    let mut line = String::new();
    for c in &ok {
        let _ = write!(line, "{}{:.1},{:.1}", if line.is_empty() { "" } else { " " }, x(c.t), y(c.ms));
    }
    let first_x = x(ok[0].t);
    let last_x = x(ok[ok.len() - 1].t);
    let area = format!("{first_x:.1},{H} {line} {last_x:.1},{H}");
    let mut fails = String::new();
    for c in pts.iter().filter(|c| !c.ok) {
        let _ = write!(fails, "<line class=\"fail\" x1=\"{0:.1}\" x2=\"{0:.1}\" y1=\"{1}\" y2=\"{2}\"/>", x(c.t), H - 10.0, H);
    }
    let last = ok[ok.len() - 1];
    let min = sorted[0];
    let max = sorted[sorted.len() - 1];
    let median = sorted[sorted.len() / 2];
    format!(
        "<div class=\"spark\"><svg viewBox=\"0 0 {W} {H}\" preserveAspectRatio=\"none\" role=\"img\" aria-label=\"Response time, last {SPARK_HOURS} hours: median {median} ms, fastest {min} ms, slowest {max} ms\">\
         <polygon class=\"area\" points=\"{area}\"/><polyline class=\"line\" pathLength=\"1\" points=\"{line}\"/>{fails}\
         <circle class=\"head\" cx=\"{lx:.1}\" cy=\"{ly:.1}\" r=\"2.6\"/></svg>\
         <p class=\"spark-meta\"><span>{SPARK_HOURS}h</span><span>p50 <b>{median}</b>ms</span><span>max <b>{max}</b>ms</span></p></div>",
        lx = x(last.t),
        ly = y(last.ms),
    )
}

fn bars(h: &History, anchor_day: Option<i64>) -> (String, Tally) {
    let mut by_day: BTreeMap<i64, Tally> = BTreeMap::new();
    for d in &h.days {
        if let Some(day) = parse_date(&d.date) {
            by_day.entry(day).or_default().add_day(d);
        }
    }
    for c in &h.checks {
        by_day.entry(day_index(c.t)).or_default().add_check(c);
    }
    let mut total = Tally::default();
    let mut out = String::new();
    for ago in (0..BAR_DAYS).rev() {
        let day = anchor_day.map(|a| a - ago);
        let t = day.and_then(|d| by_day.get(&d)).copied().unwrap_or_default();
        total.checks += t.checks;
        total.ok += t.ok;
        total.ms_sum += t.ms_sum;
        let date = day.map(|d| format!(" data-date=\"{}\"", date_of_day(d))).unwrap_or_default();
        let detail = if t.checks > 0 {
            format!(
                " data-pct=\"{}\" data-checks=\"{}\" data-ok=\"{}\" data-ms=\"{}\"",
                pct_str(t.pct().unwrap_or(0.0)),
                t.checks,
                t.ok,
                t.avg().map_or(String::new(), |m| m.to_string())
            )
        } else {
            String::new()
        };
        let _ = write!(out, "<i class=\"{}\" data-ago=\"{ago}\"{date}{detail}></i>", bar_class(t.pct()));
    }
    (out, total)
}

fn tls_chip(site: &Site, h: &History, anchor: Option<i64>) -> String {
    if !site.checks_tls() {
        return "<span class=\"chip tls na\" title=\"GitHub Pages renews this certificate automatically\">SSL · github.io</span>".into();
    }
    match (&h.tls, anchor) {
        (Some(t), Some(now)) => {
            let days = (t.expires - now).div_euclid(86_400);
            let cls = if days < 0 {
                "crit"
            } else if days < TLS_CRIT {
                "crit"
            } else if days < TLS_WARN {
                "warn"
            } else {
                "ok"
            };
            let text = if days < 0 { "SSL expired".to_string() } else { format!("SSL {days}d") };
            format!(
                "<span class=\"chip tls {cls}\" data-expires=\"{}\" title=\"Certificate expires {}{}\"><span class=\"lock\" aria-hidden=\"true\"></span><span class=\"tls-text\">{text}</span></span>",
                t.expires,
                date_of(t.expires),
                if t.issuer.is_empty() { String::new() } else { format!(" · issued by {}", esc(&t.issuer)) },
            )
        }
        _ => "<span class=\"chip tls wait\" title=\"Read on the next successful probe\">SSL · pending</span>".into(),
    }
}

fn render(sites: &[Site], dir: &Path) -> Result<BTreeMap<&'static str, String>, String> {
    let mut rows = Vec::new();
    for s in sites {
        let h = History::load(s, dir)?;
        let state = match h.last_check() {
            None => State::None,
            Some(c) if !c.ok => State::Down,
            Some(c) if c.ms > SLOW_MS => State::Slow,
            Some(_) => State::Up,
        };
        rows.push(Row { site: s, h, state, total: Tally::default() });
    }
    let anchor = rows.iter().filter_map(|r| r.h.latest_t()).max();
    let anchor_day = anchor.map(day_index);

    // ------------------------------------------------ site rows
    let mut list = String::new();
    let mut days_with_data = BTreeSet::new();
    for r in rows.iter_mut() {
        let (bar_html, total) = bars(&r.h, anchor_day);
        r.total = total;
        for d in &r.h.days {
            days_with_data.insert(d.date.clone());
        }
        for c in &r.h.checks {
            days_with_data.insert(date_of(c.t));
        }
        let s = r.site;
        let last = r.h.last_check();
        let uptime = total.pct().map_or("—".to_string(), pct_str);
        let uptime_num = total.pct().map_or(-1.0, |p| (p * 100.0).floor() / 100.0);
        let ms = last.filter(|c| c.ok).map(|c| c.ms);
        let checked = match last {
            Some(c) => format!("<time class=\"ago\" data-t=\"{}\" datetime=\"{}\">{}</time>", c.t, iso(c.t), iso(c.t).replace('T', " ")),
            None => "<span class=\"ago none\">never</span>".into(),
        };
        let code = match last {
            Some(c) if c.status > 0 => format!("<span class=\"code\">{}</span>", c.status),
            Some(c) => format!("<span class=\"code err\">{}</span>", esc(c.err.as_deref().unwrap_or("ERR"))),
            None => String::new(),
        };
        let note = if s.note.is_empty() { String::new() } else { format!("<p class=\"note\">{}</p>", esc(&s.note)) };
        let collecting = if total.checks == 0 { "<span class=\"collect\">collecting data</span>" } else { "" };
        let _ = write!(
            list,
            "<li class=\"site st-{st}\" id=\"site-{id}\" data-group=\"{grp}\" data-name=\"{name}\" data-uptime=\"{uptime_num}\" data-ms=\"{msn}\">\
             <div class=\"site-head\">\
               <span class=\"led\" aria-hidden=\"true\"></span>\
               <div class=\"who\"><h3><a href=\"{url}\" target=\"_blank\" rel=\"noopener\">{name}<span class=\"ext\" aria-hidden=\"true\">↗</span></a></h3>{note}</div>\
               <span class=\"pill\">{label}</span>\
             </div>\
             <dl class=\"facts\">\
               <div><dt>uptime 90d</dt><dd><b class=\"num\" data-count=\"{uptime_num}\">{uptime}</b>{pct_sign}</dd></div>\
               <div><dt>latency</dt><dd>{ms_html}</dd></div>\
               <div><dt>checked</dt><dd>{checked}</dd></div>\
               <div><dt>http</dt><dd>{code_or_dash}</dd></div>\
             </dl>\
             <div class=\"chips\"><span class=\"chip grp\">{grp_label}</span>{tls}{collecting}</div>\
             <div class=\"bars-wrap\">\
               <div class=\"bars\" tabindex=\"0\" role=\"group\" aria-label=\"Daily uptime for {name}, oldest to newest. Use arrow keys to read each day.\">{bar_html}</div>\
               <p class=\"bars-axis\"><span><span class=\"d90\">90 days ago</span><span class=\"d30\">30 days ago</span></span><span>today</span></p>\
             </div>\
             {spark}\
             </li>\n",
            st = r.state.slug(),
            label = r.state.label(),
            id = esc(&s.id),
            grp = slug(&s.group),
            grp_label = esc(&s.group),
            name = esc(&s.name),
            url = esc(&s.url),
            msn = ms.map_or(-1, |m| m as i64),
            pct_sign = if total.checks > 0 { "<small>%</small>" } else { "" },
            ms_html = ms.map_or("—".to_string(), |m| format!("<b class=\"num\" data-count=\"{m}\">{m}</b><small>ms</small>")),
            code_or_dash = if code.is_empty() { "—".to_string() } else { code },
            tls = tls_chip(s, &r.h, anchor),
            spark = anchor.map_or_else(|| sparkline(&r.h, 0), |a| sparkline(&r.h, a)),
        );
    }

    // ------------------------------------------------ group filter chips
    let mut groups: Vec<(String, String, usize)> = Vec::new();
    for s in sites {
        match groups.iter_mut().find(|g| g.0 == s.group) {
            Some(g) => g.2 += 1,
            None => groups.push((s.group.clone(), slug(&s.group), 1)),
        }
    }
    let mut chips = format!("<button type=\"button\" class=\"seg on\" data-group=\"all\" aria-pressed=\"true\">all <b>{}</b></button>", sites.len());
    for (label, g, n) in &groups {
        let _ = write!(
            chips,
            "<button type=\"button\" class=\"seg\" data-group=\"{g}\" aria-pressed=\"false\">{} <b>{n}</b></button>",
            esc(&label.to_lowercase())
        );
    }

    // ------------------------------------------------ banner
    let with_data: Vec<&Row> = rows.iter().filter(|r| r.state != State::None).collect();
    let down: Vec<&Row> = with_data.iter().copied().filter(|r| r.state == State::Down).collect();
    let waiting = rows.len() - with_data.len();
    let (state, title, mut sub) = if with_data.is_empty() {
        (
            "collecting",
            "Collecting data".to_string(),
            "No checks recorded yet. The probe runs every 15 minutes on GitHub Actions; this page fills in as history builds up.".to_string(),
        )
    } else if down.is_empty() {
        ("ok", "All systems operational".to_string(), format!("{} of {} sites answered the last check.", with_data.len(), rows.len()))
    } else if down.len() == with_data.len() {
        ("major", "Major outage".to_string(), "Every site failed its last check.".to_string())
    } else {
        let names: Vec<String> = down.iter().map(|r| esc(&r.site.name)).collect();
        ("partial", "Partial outage".to_string(), format!("Down: {}.", names.join(", ")))
    };
    if waiting > 0 && !with_data.is_empty() {
        let _ = write!(sub, " {waiting} waiting for a first check.");
    }

    // ------------------------------------------------ incidents
    let mut incidents: Vec<(&Row, &Incident)> = rows.iter().flat_map(|r| r.h.incidents.iter().map(move |i| (r, i))).collect();
    incidents.sort_by(|a, b| b.1.start.cmp(&a.1.start).then(a.0.site.name.cmp(&b.0.site.name)));
    let n_incidents = incidents.len();
    let n_open = incidents.iter().filter(|(_, i)| i.end.is_none()).count();
    let mut inc = String::new();
    for (r, i) in incidents.iter().take(MAX_INCIDENTS) {
        let (status, dur) = match i.end {
            Some(e) => ("resolved", duration(e - i.start)),
            None => ("ongoing", format!("{}+", duration(i.last - i.start))),
        };
        let _ = write!(
            inc,
            "<li class=\"inc {status}\"><time datetime=\"{iso}\">{when}</time><span class=\"lvl\">{lvl}</span>\
             <a class=\"who\" href=\"#site-{id}\">{name}</a><span class=\"why\">{why}</span>\
             <span class=\"dur\">{dur} · {n} failed check{plural} · {status}</span></li>\n",
            iso = iso(i.start),
            when = iso(i.start).replace('T', " ").trim_end_matches(":00Z").replace('Z', ""),
            lvl = if i.end.is_none() { "ERR" } else { "WARN" },
            id = esc(&r.site.id),
            name = esc(&r.site.name),
            why = esc(&i.reason),
            n = i.checks,
            plural = if i.checks == 1 { "" } else { "s" },
        );
    }
    if inc.is_empty() {
        inc = if anchor.is_none() {
            "<li class=\"inc empty\"><span class=\"lvl\">INFO</span>No checks yet, so no incidents. Failed checks will be logged here as they happen.<span class=\"blink\" aria-hidden=\"true\">▍</span></li>".into()
        } else {
            "<li class=\"inc empty\"><span class=\"lvl\">OK</span>No failed checks in the last 90 days.<span class=\"blink\" aria-hidden=\"true\">▍</span></li>".into()
        };
    }
    if n_incidents > MAX_INCIDENTS {
        let _ = write!(inc, "<li class=\"inc more\">… {} older incident{} in data/history/*.json</li>", n_incidents - MAX_INCIDENTS, if n_incidents - MAX_INCIDENTS == 1 { "" } else { "s" });
    }

    // ------------------------------------------------ headline numbers
    let mut all = Tally::default();
    for r in &rows {
        all.checks += r.total.checks;
        all.ok += r.total.ok;
        all.ms_sum += r.total.ms_sum;
    }
    let recent = anchor.map_or(Tally::default(), |a| {
        let mut t = Tally::default();
        for r in &rows {
            for c in r.h.checks.iter().filter(|c| c.t > a - 86_400) {
                t.add_check(c);
            }
        }
        t
    });

    let n_up = with_data.iter().filter(|r| r.state != State::Down).count();
    let mut out = BTreeMap::new();
    out.insert(
        "LED_TEXT",
        if with_data.is_empty() { "awaiting first probe".to_string() } else { format!("{n_up}/{} up", rows.len()) },
    );
    out.insert("STATE", state.to_string());
    out.insert("BANNER_TITLE", title.clone());
    out.insert("BANNER_SUB", sub);
    out.insert(
        "LAST_CHECK",
        match anchor {
            Some(a) => format!("last checked <time class=\"ago\" data-t=\"{a}\" datetime=\"{}\">{}</time>", iso(a), iso(a).replace('T', " ")),
            None => "waiting for the first probe run".into(),
        },
    );
    out.insert("LAST_T", anchor.unwrap_or(0).to_string());
    out.insert("N_SITES", rows.len().to_string());
    out.insert("N_UP", n_up.to_string());
    out.insert("N_CHECKS", all.checks.to_string());
    out.insert("UPTIME", all.pct().map_or("—".to_string(), pct_str));
    out.insert("UPTIME_NUM", all.pct().map_or("-1".to_string(), |p| format!("{}", (p * 100.0).floor() / 100.0)));
    out.insert("UPTIME_UNIT", if all.checks > 0 { "<small>%</small>".into() } else { String::new() });
    out.insert("AVG_MS", recent.avg().map_or("—".to_string(), |m| m.to_string()));
    out.insert("AVG_MS_NUM", recent.avg().map_or("-1".to_string(), |m| m.to_string()));
    out.insert("AVG_UNIT", if recent.avg().is_some() { "<small>ms</small>".into() } else { String::new() });
    out.insert("DAYS_OF_DATA", days_with_data.len().min(BAR_DAYS as usize).to_string());
    out.insert("DAYS_PCT", format!("{:.1}", days_with_data.len().min(BAR_DAYS as usize) as f64 * 100.0 / BAR_DAYS as f64));
    out.insert("GROUP_CHIPS", chips);
    out.insert("SITES", list);
    out.insert("INCIDENTS", inc);
    out.insert("N_INCIDENTS", n_incidents.to_string());
    out.insert("N_OPEN", n_open.to_string());
    out.insert("TITLE", title);
    out.insert(
        "FAVICON_COLOR",
        match state {
            "ok" => "%233dff9a",
            "partial" => "%23ffb547",
            "major" => "%23ff4d5e",
            _ => "%238b9bb0",
        }
        .into(),
    );
    out.insert("REPO", REPO.into());
    out.insert("TLS_WARN", TLS_WARN.to_string());
    out.insert("SLOW_MS", SLOW_MS.to_string());
    Ok(out)
}

fn build() -> Result<(String, usize), String> {
    let sites = load_sites(SITES)?;
    let mut page = fs::read_to_string(TEMPLATE).map_err(|e| format!("can't read {TEMPLATE}: {e}"))?;
    page = page.replace("{{GENERATED_NOTE}}", "Generated by the Rust builder from data/sites.toml and data/history/*.json. Do not edit by hand; run `cargo run --release`.");
    let vals = render(&sites, Path::new(HISTORY_DIR))?;
    for (k, v) in &vals {
        page = page.replace(&format!("{{{{{k}}}}}"), v);
    }
    if let Some(pos) = page.find("{{") {
        let end = page[pos..].find("}}").map_or(pos + 20, |e| pos + e + 2);
        return Err(format!("{TEMPLATE} has an unknown placeholder {}", &page[pos..end]));
    }
    // Fingerprint everything inside <main>, so the page can tell on refresh
    // whether anything changed.
    let fp = fingerprint(&page);
    page = page.replace("__FINGERPRINT__", &fp);
    Ok((page, sites.len()))
}

fn main() {
    let check = env::args().any(|a| a == "--check");
    match build() {
        Ok((page, n)) => {
            if check {
                if fs::read_to_string(OUTPUT).unwrap_or_default() != page {
                    eprintln!("✗ {OUTPUT} is out of date. Run `cargo run --release` and commit the result.");
                    process::exit(1);
                }
                println!("✓ {OUTPUT} is up to date ({n} sites)");
            } else if let Err(e) = fs::write(OUTPUT, page) {
                eprintln!("✗ can't write {OUTPUT}: {e}");
                process::exit(1);
            } else {
                println!("✓ Built {OUTPUT}: {n} sites");
            }
        }
        Err(e) => {
            eprintln!("✗ {e}");
            process::exit(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent_never_rounds_up() {
        assert_eq!(pct_str(100.0), "100");
        assert_eq!(pct_str(99.999), "99.99");
        assert_eq!(pct_str(98.5), "98.5");
        assert_eq!(pct_str(0.0), "0");
    }

    #[test]
    fn durations() {
        assert_eq!(duration(60), "1 min");
        assert_eq!(duration(3600), "1 h");
        assert_eq!(duration(3660), "1 h 1 min");
        assert_eq!(duration(90_000), "1 d 1 h");
    }
}

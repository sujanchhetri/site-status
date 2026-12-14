//! Checks every site in data/sites.toml once and appends the results to
//! data/history/<id>.json. Run by .github/workflows/probe.yml every 15 minutes.
//!
//!     cargo run --release --features probe --bin probe
//!     cargo run --release --features probe --bin probe -- --history /tmp/h   # write elsewhere
//!
//! A site being down is not an error: the probe records it and exits 0.
//! It only fails on a broken config or an unwritable history file.

use site_status::*;
use std::collections::BTreeMap;
use std::io::{self, Read};
use std::net::{TcpStream, ToSocketAddrs};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use std::{env, fs, process, thread};

const TIMEOUT: Duration = Duration::from_secs(20);
const USER_AGENT: &str = "site-status-probe/1.0 (+https://github.com/sujanchhetri/site-status)";
/// Read at most this much of a page; we only need to know it arrives.
const BODY_LIMIT: u64 = 5 * 1024 * 1024;

struct Outcome {
    check: Check,
    tls: Option<Tls>,
    tls_err: Option<String>,
}

fn main() {
    let args: Vec<String> = env::args().collect();
    let arg = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
    let dir = PathBuf::from(arg("--history").unwrap_or_else(|| HISTORY_DIR.into()));
    let sites = load_sites(&arg("--sites").unwrap_or_else(|| SITES.into())).unwrap_or_else(|e| fail(&e));
    fs::create_dir_all(&dir).unwrap_or_else(|e| fail(&format!("can't create {}: {e}", dir.display())));

    let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let agent = ureq::AgentBuilder::new()
        .timeout(TIMEOUT)
        .redirects(5)
        .user_agent(USER_AGENT)
        .try_proxy_from_env(true)
        .build();

    // Check all sites in parallel; each takes at most ~2 × TIMEOUT.
    let outcomes: Vec<Outcome> = thread::scope(|s| {
        let handles: Vec<_> = sites.iter().map(|site| s.spawn(|| probe(&agent, site, now))).collect();
        handles.into_iter().map(|h| h.join().expect("probe thread")).collect()
    });

    let mut down = 0;
    for (site, out) in sites.iter().zip(outcomes) {
        let mut h = History::load(site, &dir).unwrap_or_else(|e| fail(&e));
        h.id = site.id.clone();
        h.url = site.url.clone();
        let c = &out.check;
        let tls = match (&out.tls, &out.tls_err) {
            (Some(t), _) => format!("  cert {}d", (t.expires - now).div_euclid(86_400)),
            (None, Some(e)) => format!("  cert ? ({e})"),
            _ => String::new(),
        };
        if c.ok {
            println!("✓ {:<34} {} {:>5} ms{tls}", site.name, c.status, c.ms);
        } else {
            down += 1;
            println!("✗ {:<34} {}{tls}", site.name, c.err.as_deref().unwrap_or("failed"));
        }
        if let Some(t) = out.tls {
            h.tls = Some(t);
        }
        record(&mut h, out.check, now);
        let path = site.history_path(&dir);
        fs::write(&path, to_json(&h)).unwrap_or_else(|e| fail(&format!("can't write {}: {e}", path.display())));
    }
    println!("{} checked, {} up, {} down", sites.len(), sites.len() - down, down);
}

fn fail(msg: &str) -> ! {
    eprintln!("✗ {msg}");
    process::exit(1);
}

fn probe(agent: &ureq::Agent, site: &Site, now: i64) -> Outcome {
    let start = Instant::now();
    let res = agent.get(&site.url).call();
    let (ok, status, err) = match res {
        Ok(resp) => {
            let status = resp.status();
            let mut reader = resp.into_reader().take(BODY_LIMIT);
            match io::copy(&mut reader, &mut io::sink()) {
                Ok(_) => (true, status, None),
                Err(e) => (false, status, Some(short(&format!("Body cut off: {e}")))),
            }
        }
        Err(ureq::Error::Status(code, _)) => (false, code, Some(format!("HTTP {code}"))),
        Err(ureq::Error::Transport(t)) => {
            let kind = match t.kind() {
                ureq::ErrorKind::Dns => "DNS lookup failed",
                ureq::ErrorKind::ConnectionFailed => "Connection failed",
                ureq::ErrorKind::TooManyRedirects => "Too many redirects",
                ureq::ErrorKind::InvalidUrl => "Invalid URL",
                ureq::ErrorKind::ProxyConnect | ureq::ErrorKind::ProxyUnauthorized => "Proxy refused",
                ureq::ErrorKind::Io => {
                    let m = t.to_string().to_lowercase();
                    if m.contains("timed out") || m.contains("timeout") {
                        "Timed out"
                    } else if m.contains("certificate") || m.contains("tls") {
                        "TLS error"
                    } else {
                        "Network error"
                    }
                }
                _ => "Request failed",
            };
            (false, 0, Some(kind.to_string()))
        }
    };
    let ms = start.elapsed().as_millis().min(u32::MAX as u128) as u32;
    let check = Check { t: now, ok, status, ms, err };
    let (tls, tls_err) = if site.checks_tls() {
        match cert_expiry(site.host(), now) {
            Ok(t) => (Some(t), None),
            Err(e) => (None, Some(e)),
        }
    } else {
        (None, None)
    };
    Outcome { check, tls, tls_err }
}

fn short(s: &str) -> String {
    s.chars().take(100).collect()
}

/// Opens a TLS connection to host:443 and reads the leaf certificate's expiry.
fn cert_expiry(host: &str, now: i64) -> Result<Tls, String> {
    let addr = (host, 443)
        .to_socket_addrs()
        .map_err(|e| format!("resolve: {e}"))?
        .next()
        .ok_or("no address")?;
    let mut sock = TcpStream::connect_timeout(&addr, TIMEOUT).map_err(|e| format!("connect: {e}"))?;
    sock.set_read_timeout(Some(TIMEOUT)).ok();
    sock.set_write_timeout(Some(TIMEOUT)).ok();

    // ring is all we need to read a certificate's dates; post-quantum key
    // exchange (the reason for the deprecation) doesn't matter here.
    #[allow(deprecated)]
    let provider = rustls::crypto::ring::default_provider();
    let roots = rustls::RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() };
    let config = rustls::ClientConfig::builder_with_provider(Arc::new(provider))
        .with_safe_default_protocol_versions()
        .map_err(|e| e.to_string())?
        .with_root_certificates(roots)
        .with_no_client_auth();
    let name = rustls::pki_types::ServerName::try_from(host.to_string()).map_err(|e| e.to_string())?;
    let mut conn = rustls::ClientConnection::new(Arc::new(config), name).map_err(|e| e.to_string())?;
    while conn.is_handshaking() {
        conn.complete_io(&mut sock).map_err(|e| format!("handshake: {e}"))?;
    }
    let der = conn.peer_certificates().and_then(|c| c.first()).ok_or("no certificate")?;
    let (_, cert) = x509_parser::parse_x509_certificate(der.as_ref()).map_err(|e| format!("parse: {e}"))?;
    let issuer = cert
        .issuer()
        .iter_organization()
        .chain(cert.issuer().iter_common_name())
        .find_map(|a| a.as_str().ok())
        .unwrap_or("")
        .to_string();
    Ok(Tls { expires: cert.validity().not_after.timestamp(), checked: now, issuer })
}

/// Appends a check, tracks incidents, rolls old raw checks into daily summaries
/// and drops anything older than KEEP_DAYS.
fn record(h: &mut History, check: Check, now: i64) {
    h.note = None;

    // Incidents: a run of failed checks.
    let open = h.incidents.last_mut().filter(|i| i.end.is_none());
    match (check.ok, open) {
        (false, Some(i)) => {
            i.last = check.t;
            i.checks += 1;
        }
        (false, None) => h.incidents.push(Incident {
            start: check.t,
            end: None,
            last: check.t,
            checks: 1,
            reason: check.err.clone().unwrap_or_else(|| "Check failed".into()),
        }),
        (true, Some(i)) => i.end = Some(check.t),
        (true, None) => {}
    }
    h.checks.push(check);
    h.checks.sort_by_key(|c| c.t);

    let today = day_index(now);
    let first_raw_day = today - (RAW_DAYS - 1);
    let first_kept_day = today - (KEEP_DAYS - 1);

    // Roll raw checks from before the raw window into daily summaries.
    let mut by_day: BTreeMap<i64, Vec<&Check>> = BTreeMap::new();
    for c in h.checks.iter().filter(|c| day_index(c.t) < first_raw_day) {
        by_day.entry(day_index(c.t)).or_default().push(c);
    }
    for (day, cs) in by_day {
        let s = summarise(date_of_day(day), &cs);
        match h.days.iter_mut().find(|d| d.date == s.date) {
            Some(d) => *d = merge_day(d, &s),
            None => h.days.push(s),
        }
    }
    h.checks.retain(|c| day_index(c.t) >= first_raw_day);
    h.days.retain(|d| parse_date(&d.date).is_some_and(|day| day >= first_kept_day));
    h.days.sort_by(|a, b| a.date.cmp(&b.date));
    h.incidents.retain(|i| day_index(i.end.unwrap_or(i.last)) >= first_kept_day);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chk(t: i64, ok: bool, ms: u32) -> Check {
        Check { t, ok, status: if ok { 200 } else { 503 }, ms, err: (!ok).then(|| "HTTP 503".into()) }
    }

    #[test]
    fn rolls_and_tracks_incidents() {
        let mut h = History::default();
        let day0 = 20_000 * 86_400;
        // Day 0: three checks, one failure; then a check three days later.
        record(&mut h, chk(day0 + 10, true, 100), day0 + 10);
        record(&mut h, chk(day0 + 20, false, 0), day0 + 20);
        record(&mut h, chk(day0 + 30, true, 300), day0 + 30);
        assert_eq!(h.incidents.len(), 1);
        assert_eq!(h.incidents[0].end, Some(day0 + 30));
        let later = day0 + 3 * 86_400;
        record(&mut h, chk(later, false, 0), later);
        assert_eq!(h.checks.len(), 1, "old raw checks rolled up");
        assert_eq!(h.days.len(), 1);
        let d = &h.days[0];
        assert_eq!((d.checks, d.ok, d.avg_ms, d.min_ms, d.max_ms), (3, 2, 200, 100, 300));
        assert_eq!(h.incidents.len(), 2);
        assert!(h.incidents[1].end.is_none());
        // 100 days on, everything is dropped except the newest check.
        let far = day0 + 100 * 86_400;
        record(&mut h, chk(far, true, 50), far);
        assert!(h.days.is_empty());
        // The incident that was still open is closed by this success and kept.
        assert_eq!(h.incidents.len(), 1);
        assert_eq!(h.incidents[0].end, Some(far));
        assert_eq!(h.checks.len(), 1);
    }
}

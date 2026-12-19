<div align="center">

# 📟 site-status

**Uptime for Sujan Chhetri's websites, checked every 15 minutes by GitHub Actions and published as a terminal-style status page.**

[![Live site](https://img.shields.io/badge/live-sujan.najusdigital.com%2Fsite--status-3dff9a?style=for-the-badge&labelColor=0d1218)](https://sujan.najusdigital.com/site-status/)

![Rust](https://img.shields.io/badge/Rust-probe%20%2B%20builder-000?logo=rust)
![TypeScript](https://img.shields.io/badge/TypeScript-strict-3178c6?logo=typescript&logoColor=white)
![GitHub Pages](https://img.shields.io/badge/hosted%20on-GitHub%20Pages-222?logo=github)
![Check](https://github.com/sujanchhetri/site-status/actions/workflows/check.yml/badge.svg)
![Probe](https://github.com/sujanchhetri/site-status/actions/workflows/probe.yml/badge.svg)
![Visitors](https://hits.sh/sujanchhetri.github.io/site-status.svg?label=visitors&color=3dff9a)

<img src="assets/preview-desktop.png" alt="site-status on desktop" width="720">

</div>

## What it watches

| Group | Sites |
| --- | --- |
| Custom domains | [najusdigital.com](https://najusdigital.com/), [playprintgrow.com](https://playprintgrow.com/), [blogue.tech](https://blogue.tech/) |
| GitHub Pages (on sujan.najusdigital.com) | [portfolio](https://sujan.najusdigital.com/), [doomsday-watch-tree](https://sujan.najusdigital.com/doomsday-watch-tree/), [game-of-the-year-timeline](https://sujan.najusdigital.com/game-of-the-year-timeline/), [anime-watch-order](https://sujan.najusdigital.com/anime-watch-order/), [nepal-dynasties](https://sujan.najusdigital.com/nepal-dynasties/), [nepal-cricket-journey](https://sujan.najusdigital.com/nepal-cricket-journey/) |

## What's on the page

- **A big overall banner** that says *All systems operational*, *Partial outage* or *Major outage*, and recolours the whole page to match. Before the first probe it says *Collecting data*.
- **90-day uptime bars** for every site, one bar per UTC day. Hover, tap, or use ← → on a focused strip to see the day's uptime %, checks and average latency. Phones show the last 30 days.
- **Response-time sparklines** for the last 48 hours, with failed checks marked in red.
- **SSL expiry chips** for every site on a custom domain (including sujan.najusdigital.com), which count down live and turn amber under 21 days and red under 7.
- **An incident log** built from runs of failed checks: when it started, how long it lasted, why, and whether it's still going.
- **Live "last checked x min ago"** labels and a warning if the probe hasn't reported for 45 minutes.
- **Auto-refresh every 5 minutes**, with a countdown ring, pause/resume and refresh-now (or press <kbd>R</kbd>). It only swaps the board when the data changed, and keeps your filter and sort.
- **Filters** (custom domains / GitHub Pages) and **sorting** (name, worst uptime, slowest), remembered in `localStorage`.
- Scan lines, a moving grid floor, a radar sweep, typed prompt, count-up numbers and scroll reveals. All of it switches off under `prefers-reduced-motion`.

No sample data is committed. Until the probe has run, every site shows *collecting data*.

<p align="center"><img src="assets/preview-mobile.png" alt="Mobile view" width="260"></p>

## How it works: GitHub Actions as a free cron

```
.github/workflows/probe.yml   every 15 min (and on demand)
        │
        ├─ cargo run --release --features probe --bin probe
        │     fetch each URL · time it · read the TLS certificate (custom domains)
        │     → append to data/history/<id>.json
        │
        ├─ cargo run --release
        │     data/sites.toml + data/history/*.json + templates/page.html → index.html
        │
        └─ commit "probe: … [skip ci]" as github-actions[bot] → GitHub Pages serves it
```

- A check **passes** when the page answers 2xx or 3xx within 20 seconds (redirects are followed). Anything over 3 s counts as *slow*.
- **History stays small.** Raw checks are kept for today and yesterday (UTC); older ones are rolled into one summary per day, and days older than 90 are dropped. Incidents are kept for 90 days. See [`data/history/README.md`](data/history/README.md) for the format.
- The commit message carries `[skip ci]`, so the bot's commits don't trigger the build check.
- The page is built from the data alone, never the clock: "N days ago" is measured from the newest check. That's what lets CI's `--check` confirm `index.html` is current. The browser then turns times into live labels.
- GitHub's scheduler can start runs late, so gaps of a few extra minutes between checks are normal.

## Switching it on

1. **Settings → Pages**: deploy from branch `main`, folder `/ (root)`.
2. **Settings → Actions → General → Workflow permissions**: choose **Read and write permissions**, so the probe can commit.
3. **Actions → Probe → Run workflow** to take the first reading now instead of waiting for the schedule.

## Add a site

1. Add a block to [`data/sites.toml`](data/sites.toml):

   ```toml
   [[site]]
   id = "my-new-site"            # history file: data/history/my-new-site.json
   name = "my-new-site.com"
   url = "https://my-new-site.com/"
   group = "Custom domains"      # any name; becomes a filter on the page
   note = "Optional one-liner"
   # tls = false                 # optional; defaults to true except on *.github.io
   ```

2. Rebuild and commit:

   ```bash
   cargo run --release          # validates sites.toml, writes index.html
   git add data/sites.toml index.html && git commit -m "Monitor my-new-site.com"
   ```

   The next probe run creates its history file. The builder checks that ids are unique slugs, URLs are `https://` and not listed twice, and names and groups aren't empty. If anything is wrong it stops with a clear message.

Don't rename an `id` once it has history, or that site's history starts again.

## File layout

```
data/sites.toml          ← what gets checked
data/history/*.json      ← written by the probe: raw checks, daily summaries, incidents, TLS expiry
templates/page.html      ← layout and styles, with {{PLACEHOLDER}} slots
src/lib.rs               ← shared types, date maths, validation
src/main.rs              ← page builder: history → index.html (supports --check)
src/bin/probe.rs         ← the probe (built with --features probe)
ts/*.ts                  ← TypeScript: refresh, clocks, filters, tooltips, motion
assets/js/               ← compiled JavaScript (committed, served by Pages)
.github/workflows/       ← probe.yml (the cron) and check.yml (CI)
```

The probe's HTTP and TLS crates sit behind a Cargo feature, so the page builder and CI's `--check` compile in seconds.

## Run locally

```bash
npm ci && npm run build                                  # TypeScript → assets/js
cargo run --release                                      # → index.html
cargo run --release --features probe --bin probe         # take a real reading (writes data/history)
cargo test --release --features probe                    # unit tests
python3 -m http.server 8000                              # open http://localhost:8000
```

The page loads ES modules, so serve it rather than opening the file.

## Credits

Built by [Sujan Chhetri](https://github.com/sujanchhetri) · [Najus Digital](https://najusdigital.com).

Licensed under [MIT](LICENSE).

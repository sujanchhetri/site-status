# Probe history

One JSON file per site in `../sites.toml`, named after its `id`. The probe
workflow (`.github/workflows/probe.yml`) writes them; don't edit by hand.

Until the first probe run, each file holds empty arrays and a `note` saying so.
That's the honest empty state: the page shows "collecting data" until checks
arrive. Nothing here is sample data.

```jsonc
{
  "id": "najusdigital",
  "url": "https://najusdigital.com/",
  "checks":    [ { "t": 1797284700, "ok": true, "status": 200, "ms": 312 } ],
  "days":      [ { "date": "2026-12-12", "checks": 96, "ok": 96, "avg_ms": 305, "min_ms": 240, "max_ms": 910 } ],
  "incidents": [ { "start": 1797200000, "end": 1797202700, "last": 1797201800, "checks": 3, "reason": "HTTP 503" } ],
  "tls":       { "expires": 1802400000, "checked": 1797284700, "issuer": "Let's Encrypt" }
}
```

- `checks`: every check from today and yesterday (UTC). Older checks are rolled
  into `days`.
- `days`: one summary per UTC day, kept for 90 days.
- `incidents`: runs of consecutive failed checks. `end` is the first good check
  afterwards, or `null` while the site is still down. Kept for 90 days.
- `tls`: certificate expiry for custom domains (`null` for `*.github.io`).

All times are Unix seconds, UTC.

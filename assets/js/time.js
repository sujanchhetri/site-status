/** Live clocks: the UTC clock in the top bar, "x min ago" labels, staleness and SSL countdowns. */
const MIN = 60;
const HOUR = 3600;
const DAY = 86400;
/** The probe runs every 15 minutes; GitHub's scheduler can lag, so allow some slack. */
const STALE_AFTER = 45 * MIN;
export const nowSec = () => Math.floor(Date.now() / 1000);
export function ago(t, now = nowSec()) {
    const s = Math.max(0, now - t);
    if (s < 45)
        return 'just now';
    if (s < HOUR)
        return `${Math.max(1, Math.round(s / MIN))} min ago`;
    if (s < DAY) {
        const h = Math.floor(s / HOUR);
        const m = Math.round((s % HOUR) / MIN);
        return m && h < 6 ? `${h} h ${m} min ago` : `${h} h ago`;
    }
    const d = Math.floor(s / DAY);
    return d === 1 ? '1 day ago' : `${d} days ago`;
}
export function utcDate(t) {
    return new Date(t * 1000).toISOString().slice(0, 10);
}
function tickClock() {
    const d = new Date();
    const iso = d.toISOString();
    const date = document.getElementById('clock-date');
    const time = document.getElementById('clock-time');
    if (date)
        date.textContent = iso.slice(0, 10);
    if (time)
        time.textContent = iso.slice(11, 19);
}
/** Refresh every relative-time label, the stale warning and the SSL chips. */
export function tickLabels() {
    const now = nowSec();
    document.querySelectorAll('time.ago[data-t]').forEach((el) => {
        const t = Number(el.dataset.t);
        if (!Number.isFinite(t))
            return;
        el.textContent = ago(t, now);
        el.title = new Date(t * 1000).toUTCString();
    });
    const board = document.getElementById('board');
    const stale = document.getElementById('stale');
    const last = Number(board?.dataset.last ?? 0);
    if (stale) {
        const late = last > 0 && now - last > STALE_AFTER;
        stale.hidden = !late;
        if (late) {
            stale.textContent = `⚠ No probe report for ${ago(last, now).replace(' ago', '')}. The status above may be out of date: the scheduled workflow may be queued, paused or failing.`;
        }
    }
    document.querySelectorAll('.chip.tls[data-expires]').forEach((el) => {
        const exp = Number(el.dataset.expires);
        const days = Math.floor((exp - now) / DAY);
        const text = el.querySelector('.tls-text');
        if (text)
            text.textContent = days < 0 ? 'SSL expired' : `SSL ${days}d`;
        const warn = Number(document.body.dataset.tlsWarn ?? 21);
        el.classList.toggle('ok', days >= warn);
        el.classList.toggle('warn', days >= 7 && days < warn);
        el.classList.toggle('crit', days < 7);
    });
}
export function startClocks() {
    tickClock();
    tickLabels();
    window.setInterval(tickClock, 1000);
    window.setInterval(tickLabels, 15000);
}

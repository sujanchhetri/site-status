/** Auto-refresh: every 5 minutes, fetch the latest index.html and swap the board in
 *  if the probe has published anything new. Pausing is remembered in localStorage. */
import { initBoard } from './board.js';
import { tickLabels } from './time.js';
const PERIOD = 5 * 60; // seconds
const KEY = 'site-status:autorefresh';
let left = PERIOD;
let paused = false;
let busy = false;
const $ = (id) => document.getElementById(id);
function render() {
    const box = $('refresh');
    const count = $('refresh-count');
    const toggle = $('refresh-toggle');
    box?.classList.toggle('paused', paused);
    box?.classList.toggle('busy', busy);
    box?.style.setProperty('--left', String(paused ? 1 : left / PERIOD));
    if (count) {
        count.textContent = busy ? 'sync…' : paused ? 'paused' : `${Math.floor(left / 60)}:${String(left % 60).padStart(2, '0')}`;
    }
    if (toggle) {
        toggle.setAttribute('aria-pressed', String(!paused));
        const lbl = toggle.querySelector('.lbl');
        if (lbl)
            lbl.textContent = paused ? 'resume' : 'pause';
        const path = toggle.querySelector('path');
        path?.setAttribute('d', paused ? 'M7 4l12 8-12 8z' : 'M9 5v14M15 5v14');
    }
}
export async function refreshNow() {
    if (busy)
        return false;
    busy = true;
    render();
    let changed = false;
    try {
        // A query string skips the CDN's cached copy; no-store skips the browser's.
        const url = `${location.pathname}?t=${Date.now()}`;
        const res = await fetch(url, { cache: 'no-store' });
        if (!res.ok)
            throw new Error(`HTTP ${res.status}`);
        const doc = new DOMParser().parseFromString(await res.text(), 'text/html');
        const fp = doc.querySelector('meta[name="status-fingerprint"]')?.getAttribute('content');
        const mine = document.querySelector('meta[name="status-fingerprint"]');
        const board = doc.getElementById('board');
        const current = $('board');
        if (fp && board && current && fp !== mine?.getAttribute('content')) {
            current.replaceWith(document.adoptNode(board));
            mine?.setAttribute('content', fp);
            document.title = doc.title;
            document.body.dataset.state = doc.body.dataset.state ?? '';
            const icon = doc.querySelector('link[rel="icon"]')?.getAttribute('href');
            if (icon)
                document.querySelector('link[rel="icon"]')?.setAttribute('href', icon);
            initBoard(false);
            changed = true;
        }
    }
    catch {
        // Offline or a deploy in progress: try again next cycle.
    }
    finally {
        busy = false;
        left = PERIOD;
        tickLabels();
        render();
    }
    return changed;
}
export function startRefresh() {
    try {
        paused = localStorage.getItem(KEY) === 'off';
    }
    catch {
        paused = false;
    }
    render();
    window.setInterval(() => {
        if (paused || busy || document.hidden)
            return;
        left -= 1;
        if (left <= 0)
            void refreshNow();
        else
            render();
    }, 1000);
    $('refresh-toggle')?.addEventListener('click', () => {
        paused = !paused;
        left = PERIOD;
        try {
            localStorage.setItem(KEY, paused ? 'off' : 'on');
        }
        catch {
            /* not remembered */
        }
        render();
    });
    $('refresh-now')?.addEventListener('click', () => void refreshNow());
    document.addEventListener('keydown', (e) => {
        const t = e.target;
        if (e.key.toLowerCase() !== 'r' || e.metaKey || e.ctrlKey || e.altKey || t.closest('input, textarea, [contenteditable]'))
            return;
        void refreshNow();
    });
    // Coming back to a tab that has been hidden a while: refresh straight away.
    document.addEventListener('visibilitychange', () => {
        if (!document.hidden && !paused && left < PERIOD - 60)
            void refreshNow();
    });
}

/** Everything inside <main id="board">: filters, sorting, bar tooltips, counters and reveals.
 *  `initBoard` runs on load and again after each auto-refresh swaps the board in. */
import { reducedMotion } from './motion.js';
import { utcDate, nowSec } from './time.js';
const KEY_GROUP = 'site-status:group';
const KEY_SORT = 'site-status:sort';
function load(key, fallback) {
    try {
        return localStorage.getItem(key) ?? fallback;
    }
    catch {
        return fallback;
    }
}
function save(key, value) {
    try {
        localStorage.setItem(key, value);
    }
    catch {
        /* private mode: fine, the choice just isn't remembered */
    }
}
// ------------------------------------------------------------ filters & sort
function press(container, attr, value) {
    let found = false;
    container.querySelectorAll(`.seg[${attr}]`).forEach((b) => {
        const on = b.getAttribute(attr) === value;
        found || (found = on);
        b.classList.toggle('on', on);
        b.setAttribute('aria-pressed', String(on));
    });
    return found;
}
function applyGroup(group) {
    const box = document.getElementById('groups');
    if (!box)
        return;
    if (!press(box, 'data-group', group)) {
        group = 'all';
        press(box, 'data-group', group);
    }
    document.querySelectorAll('#sites > .site').forEach((li) => {
        li.classList.toggle('hide', group !== 'all' && li.dataset.group !== group);
    });
}
function applySort(sort) {
    const box = document.getElementById('sorts');
    const list = document.getElementById('sites');
    if (!box || !list)
        return;
    if (!press(box, 'data-sort', sort)) {
        sort = 'config';
        press(box, 'data-sort', sort);
    }
    const items = Array.from(list.querySelectorAll(':scope > .site'));
    items.forEach((li, i) => {
        if (!li.dataset.order)
            li.dataset.order = String(i);
    });
    const num = (li, k) => Number(li.dataset[k] ?? -1);
    items.sort((a, b) => {
        switch (sort) {
            case 'name':
                return (a.dataset.name ?? '').localeCompare(b.dataset.name ?? '');
            case 'uptime': {
                // Worst first: that's what you came to look at. No data sinks to the bottom.
                const ua = num(a, 'uptime'), ub = num(b, 'uptime');
                return (ua < 0 ? 1e9 : ua) - (ub < 0 ? 1e9 : ub);
            }
            case 'ms': {
                const ma = num(a, 'ms'), mb = num(b, 'ms');
                return (mb < 0 ? -1 : mb) - (ma < 0 ? -1 : ma);
            }
            default:
                return Number(a.dataset.order) - Number(b.dataset.order);
        }
    });
    // FLIP so rows glide to their new place.
    const before = new Map(items.map((li) => [li, li.getBoundingClientRect().top]));
    items.forEach((li) => list.appendChild(li));
    if (reducedMotion())
        return;
    items.forEach((li) => {
        const dy = (before.get(li) ?? 0) - li.getBoundingClientRect().top;
        if (Math.abs(dy) < 1)
            return;
        li.animate([{ transform: `translateY(${dy}px)` }, { transform: 'none' }], { duration: 420, easing: 'cubic-bezier(.2,.8,.2,1)' });
    });
}
let wired = false;
function wireToolbar() {
    if (wired)
        return;
    wired = true;
    // Delegated on document so it survives the board being swapped.
    document.addEventListener('click', (e) => {
        const btn = e.target.closest('.seg');
        if (!btn)
            return;
        if (btn.dataset.group) {
            save(KEY_GROUP, btn.dataset.group);
            applyGroup(btn.dataset.group);
        }
        else if (btn.dataset.sort) {
            save(KEY_SORT, btn.dataset.sort);
            applySort(btn.dataset.sort);
        }
    });
}
// ------------------------------------------------------------ bar tooltips
const tip = () => document.getElementById('tip');
function describe(bar) {
    const ago = Number(bar.dataset.ago ?? 0);
    // Without data the builder can't know dates; work them out from today.
    const date = bar.dataset.date ?? utcDate(nowSec() - ago * 86400);
    const when = ago === 0 ? `${date} · today` : `${date}`;
    const cls = bar.classList.contains('g') ? 'g' : bar.classList.contains('w') ? 'w' : bar.classList.contains('r') ? 'r' : 'n';
    if (!bar.dataset.checks) {
        return `<b>${when}</b><span class="pct n">no data</span>${ago === 0 ? 'collecting data' : 'not monitored yet'}`;
    }
    const ms = bar.dataset.ms ? ` · avg ${bar.dataset.ms} ms` : '';
    return `<b>${when}</b><span class="pct ${cls}">${bar.dataset.pct}% up</span>${bar.dataset.ok}/${bar.dataset.checks} checks ok${ms}`;
}
function showTip(bar) {
    const el = tip();
    if (!el)
        return;
    document.querySelectorAll('.bars i.on').forEach((b) => b.classList.remove('on'));
    bar.classList.add('on');
    el.innerHTML = describe(bar);
    el.classList.add('show');
    el.setAttribute('aria-hidden', 'false');
    const r = bar.getBoundingClientRect();
    const w = el.offsetWidth;
    const h = el.offsetHeight;
    const x = Math.min(Math.max(8, r.left + r.width / 2 - w / 2), window.innerWidth - w - 8);
    const y = r.top - h - 10 < 60 ? r.bottom + 10 : r.top - h - 10;
    el.style.left = `${x}px`;
    el.style.top = `${y}px`;
    const strip = bar.parentElement;
    strip?.setAttribute('aria-label', strip.getAttribute('aria-label')?.split(' — ')[0] + ' — ' + el.textContent);
}
function hideTip() {
    const el = tip();
    el?.classList.remove('show');
    el?.setAttribute('aria-hidden', 'true');
    document.querySelectorAll('.bars i.on').forEach((b) => b.classList.remove('on'));
}
const visibleBars = (strip) => Array.from(strip.querySelectorAll('i')).filter((b) => b.offsetParent !== null);
let tipsWired = false;
let pointerFocus = false;
function wireTips() {
    if (tipsWired)
        return;
    tipsWired = true;
    document.addEventListener('pointerover', (e) => {
        const bar = e.target.closest('.bars i');
        if (bar)
            showTip(bar);
    });
    document.addEventListener('pointerout', (e) => {
        if (e.target.closest('.bars i') && !e.relatedTarget?.closest?.('.bars i'))
            hideTip();
    });
    // Touch: tap a bar to read it, tap elsewhere to close.
    document.addEventListener('pointerdown', (e) => {
        const bar = e.target.closest('.bars i');
        pointerFocus = true;
        window.setTimeout(() => (pointerFocus = false), 0);
        if (bar)
            showTip(bar);
        else
            hideTip();
    });
    document.addEventListener('keydown', (e) => {
        const strip = e.target.closest?.('.bars');
        if (!strip)
            return;
        const bars = visibleBars(strip);
        if (!bars.length)
            return;
        let i = bars.findIndex((b) => b.classList.contains('on'));
        if (e.key === 'ArrowLeft')
            i = i < 0 ? bars.length - 1 : Math.max(0, i - 1);
        else if (e.key === 'ArrowRight')
            i = i < 0 ? bars.length - 1 : Math.min(bars.length - 1, i + 1);
        else if (e.key === 'Home')
            i = 0;
        else if (e.key === 'End')
            i = bars.length - 1;
        else if (e.key === 'Escape')
            return hideTip();
        else
            return;
        e.preventDefault();
        showTip(bars[i]);
    });
    document.addEventListener('focusin', (e) => {
        const strip = e.target.closest?.('.bars');
        // Keyboard focus starts on today; a click already chose its bar.
        if (strip && !pointerFocus) {
            const bars = visibleBars(strip);
            if (bars.length)
                showTip(bars[bars.length - 1]);
        }
    });
    document.addEventListener('focusout', (e) => {
        if (e.target.closest?.('.bars'))
            hideTip();
    });
    window.addEventListener('scroll', hideTip, { passive: true });
}
// ------------------------------------------------------------ motion
function splitTitle() {
    const h = document.querySelector('[data-split]');
    if (!h || h.dataset.done || reducedMotion())
        return;
    const text = h.textContent ?? '';
    h.setAttribute('aria-label', text);
    h.innerHTML = '';
    // Letters animate one by one, but stay grouped in words so lines only break between words.
    let i = 0;
    text.split(' ').forEach((word, w) => {
        if (w > 0)
            h.appendChild(document.createTextNode(' '));
        const ws = document.createElement('span');
        ws.className = 'word';
        ws.setAttribute('aria-hidden', 'true');
        [...word].forEach((c) => {
            const s = document.createElement('span');
            s.className = 'ch';
            s.style.setProperty('--i', String(i++));
            s.textContent = c;
            ws.appendChild(s);
        });
        h.appendChild(ws);
        i++;
    });
    h.dataset.done = '1';
}
function typePrompt() {
    const el = document.querySelector('[data-type]');
    if (!el)
        return;
    const text = el.dataset.type ?? '';
    if (reducedMotion()) {
        el.textContent = text;
        return;
    }
    let i = 0;
    el.textContent = '';
    const step = () => {
        el.textContent = text.slice(0, ++i);
        if (i < text.length)
            window.setTimeout(step, 28 + Math.random() * 40);
    };
    window.setTimeout(step, 700);
}
function countUp(root) {
    root.querySelectorAll('.num[data-count]').forEach((el) => {
        const target = Number(el.dataset.count);
        if (!Number.isFinite(target) || target < 0)
            return;
        const final = el.textContent ?? '';
        const decimals = (final.split('.')[1] ?? '').length;
        if (reducedMotion() || target === 0)
            return;
        const start = performance.now();
        const dur = 1100 + Math.min(700, target);
        const frame = (now) => {
            const p = Math.min(1, (now - start) / dur);
            const eased = 1 - Math.pow(1 - p, 4);
            el.textContent = p < 1 ? (target * eased).toFixed(decimals) : final;
            if (p < 1)
                requestAnimationFrame(frame);
        };
        requestAnimationFrame(frame);
    });
}
function reveal(root) {
    const items = root.querySelectorAll('.rv, .site, .pipe li');
    if (reducedMotion() || !('IntersectionObserver' in window)) {
        items.forEach((el) => el.classList.add('in', 'lit'));
        return;
    }
    const io = new IntersectionObserver((entries) => {
        entries.forEach((en) => {
            if (!en.isIntersecting)
                return;
            const el = en.target;
            el.classList.add('in');
            if (el.classList.contains('site')) {
                el.classList.add('anim');
                countUp(el);
            }
            io.unobserve(el);
        });
    }, { rootMargin: '0px 0px -8% 0px', threshold: 0.08 });
    items.forEach((el) => {
        if (el.classList.contains('site'))
            el.classList.add('rv');
        io.observe(el);
    });
    // Pipeline steps light up one after another as the section scrolls through.
    const steps = Array.from(root.querySelectorAll('.pipe li'));
    const light = () => {
        const line = window.innerHeight * 0.75;
        steps.forEach((s) => s.classList.toggle('lit', s.getBoundingClientRect().top < line));
    };
    window.addEventListener('scroll', light, { passive: true });
    light();
}
function staggerBars(root) {
    root.querySelectorAll('.bars').forEach((strip) => {
        strip.querySelectorAll('i').forEach((b, i) => b.style.setProperty('--k', String(i % 90)));
    });
}
let progressWired = false;
function scrollProgress() {
    if (progressWired)
        return;
    progressWired = true;
    const bar = document.querySelector('.progress');
    if (!bar)
        return;
    const update = () => {
        const max = document.documentElement.scrollHeight - window.innerHeight;
        bar.style.setProperty('--p', String(max > 0 ? window.scrollY / max : 0));
    };
    window.addEventListener('scroll', update, { passive: true });
    window.addEventListener('resize', update);
    update();
}
/** Set up the board. `fresh` is false after an auto-refresh, where entrance animations would be noise. */
export function initBoard(fresh) {
    wireToolbar();
    wireTips();
    scrollProgress();
    staggerBars(document);
    applyGroup(load(KEY_GROUP, 'all'));
    applySort(load(KEY_SORT, 'config'));
    if (fresh) {
        splitTitle();
        typePrompt();
        countUp(document.querySelector('.stats') ?? document);
        reveal(document);
    }
    else {
        document.querySelectorAll('.rv, .site').forEach((el) => el.classList.add('in'));
        document.querySelectorAll('.pipe li').forEach((el) => el.classList.add('lit'));
        const cmd = document.querySelector('[data-type]');
        if (cmd)
            cmd.textContent = cmd.dataset.type ?? '';
    }
}

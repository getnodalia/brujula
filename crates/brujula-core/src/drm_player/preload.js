// SPDX-License-Identifier: GPL-3.0-or-later
// What the pages of Brújula's DRM player get before they start: passkeys, and lists that can be
// seen.
//
// Passkeys: the engine of the player has no QR dialog of its own, so the pages in it get the same
// WebAuthn objects as in any other tab of Brújula (passkeys_main.js, put in place of PAGE_SCRIPT
// when this file is written) and Brújula shows the code. This half runs in a world the page cannot
// see. Who asks is not said here: embed.js takes it from the frame.
const { contextBridge, ipcRenderer, webFrame } = require('electron');

const MAX = 64 * 1024;
const ID = /^[a-z0-9]{8,80}$/;

// Off screen, the list of a <select> is a window that nobody draws. Chromium also has one that is
// part of the page, so a list gets that one while it is open. It has a look of its own, because
// what the page says about its options was meant for a window of the system: dark letters on a
// dark player, say. It stays where it opened: the controls of a player hide, and would take the
// list with them.
const LIST = 'data-brujula-list';
const OPEN = `select[${LIST}]`;
webFrame.insertCSS(
  `${OPEN}, ${OPEN}::picker(select) { appearance: base-select !important; }
  ${OPEN} {
    align-items: center !important;
    color: var(--brujula-list-ink) !important;
    background-color: var(--brujula-list-paper) !important;
    font: var(--brujula-list-font) !important;
  }
  ${OPEN}::picker-icon { display: var(--brujula-list-arrow) !important; }
  ${OPEN}::picker(select) {
    --ink: #1b1d1c;
    --paper: #ffffff;
    --edge: rgb(0 0 0 / 14%);
    position: fixed !important;
    position-area: none !important;
    inset: var(--brujula-list-place) !important;
    box-sizing: border-box !important;
    margin: 0 !important;
    padding: 6px !important;
    min-width: max(var(--brujula-list-width), 180px) !important;
    max-width: min(340px, 90vw) !important;
    max-height: var(--brujula-list-room) !important;
    overflow: hidden auto !important;
    overscroll-behavior: contain !important;
    opacity: 1 !important;
    filter: none !important;
    color: var(--ink) !important;
    background: var(--paper) !important;
    border: 1px solid var(--edge) !important;
    border-radius: 12px !important;
    box-shadow: 0 8px 28px rgb(0 0 0 / 32%) !important;
    font-family: var(--brujula-list-family) !important;
    font-size: 14px !important;
    line-height: 20px !important;
    text-align: start !important;
    text-shadow: none !important;
    scrollbar-width: thin !important;
    scrollbar-color: color-mix(in srgb, var(--ink) 35%, transparent) transparent !important;
  }
  ${OPEN}[${LIST}='dark']::picker(select) {
    --ink: #f2f4f3;
    --paper: #232625;
    --edge: rgb(255 255 255 / 14%);
  }
  ${OPEN} :is(option, optgroup, legend) {
    font-family: inherit !important;
    font-size: inherit !important;
    line-height: inherit !important;
    text-indent: 0 !important;
    text-transform: none !important;
    letter-spacing: normal !important;
    opacity: 1 !important;
    color: inherit !important;
    background: none !important;
  }
  ${OPEN} option {
    display: flex !important;
    box-sizing: border-box !important;
    align-items: center !important;
    gap: 8px !important;
    min-height: 32px !important;
    margin: 0 !important;
    padding: 6px 12px 6px 8px !important;
    border: 0 !important;
    border-radius: 8px !important;
    outline: none !important;
    font-weight: 400 !important;
    white-space: normal !important;
  }
  ${OPEN} option[hidden] { display: none !important; }
  ${OPEN} option:is(:hover, :focus):not(:disabled) {
    background: color-mix(in srgb, currentColor 12%, transparent) !important;
  }
  ${OPEN} option:checked { font-weight: 600 !important; }
  ${OPEN} option:disabled { opacity: .45 !important; }
  ${OPEN} optgroup {
    margin: 0 !important;
    padding: 4px 0 0 !important;
    color: color-mix(in srgb, var(--ink) 65%, transparent) !important;
    font-size: 12px !important;
    font-weight: 600 !important;
  }
  ${OPEN} optgroup option { color: var(--ink) !important; font-size: 14px !important; }`,
  { cssOrigin: 'user' },
);
// The subtitles of Apple TV are a menu that the page draws itself, next to the list of languages
// above. It gets the same look, so that both read as one player: dark whatever the theme, because it
// is always over a film, and clear of the button that opens it.
const MENU = '.contextual-menu--subtitles';
const CHOSEN = `${MENU} button:has(.contextual-menu-item__icon-container svg)`;
webFrame.insertCSS(
  `${MENU} {
    --ctxmenu-item-min-width: 220px !important;
    --ctxmenu-item-max-width: 340px !important;
    --ctxmenu-item-color: #f2f4f3 !important;
    box-sizing: border-box !important;
    padding: 6px !important;
    translate: 0 -18px !important;
    border-radius: 12px !important;
    color: #f2f4f3 !important;
  }
  ${MENU}::before {
    background: #232625 !important;
    backdrop-filter: none !important;
    box-shadow: inset 0 0 0 1px rgb(255 255 255 / 14%), 0 8px 28px rgb(0 0 0 / 32%) !important;
  }
  ${MENU} .contextual-menu__list { min-width: 0 !important; margin: 0 !important; padding: 0 !important; }
  ${MENU} .contextual-menu__group { border: 0 !important; }
  ${MENU} .contextual-menu__group + .contextual-menu__group {
    margin-top: 6px !important;
    padding-top: 6px !important;
    border-top: 1px solid rgb(255 255 255 / 14%) !important;
  }
  ${MENU} .contextual-menu__group-title {
    display: block !important;
    padding: 4px 8px !important;
    color: rgb(242 244 243 / 65%) !important;
    font-size: 12px !important;
    font-weight: 600 !important;
    line-height: 20px !important;
  }
  ${MENU} .contextual-menu-item {
    border: 0 !important;
    border-radius: 8px !important;
    background: none !important;
  }
  ${MENU} .contextual-menu-item > :is(button, label) {
    appearance: none !important;
    box-sizing: border-box !important;
    height: auto !important;
    min-height: 32px !important;
    padding: 6px 12px 6px 8px !important;
    border: 0 !important;
    border-radius: 8px !important;
    color: inherit !important;
    font-size: 14px !important;
    font-weight: 400 !important;
    line-height: 20px !important;
  }
  ${MENU} .contextual-menu-item:is(:hover, :has(:focus-visible)) > :is(button, label) {
    background: rgb(242 244 243 / 12%) !important;
  }
  ${MENU} .contextual-menu-item > :is(button, label):focus-visible { outline: none !important; }
  ${MENU} .contextual-menu-item > label { padding-left: 24px !important; }
  ${MENU} .contextual-menu-item__option-wrapper--icon-start { gap: 6px !important; }
  ${MENU} .contextual-menu-item__option-wrapper--icon-start .contextual-menu-item__icon-container,
  ${CHOSEN} svg { display: block !important; width: 10px !important; height: 10px !important; }
  ${CHOSEN} { font-weight: 600 !important; }
  ${MENU} .contextual-menu-item__option-text { color: inherit !important; }
  ${MENU} .contextual-menu-item__subtext {
    color: rgb(242 244 243 / 65%) !important;
    font-size: 12px !important;
    line-height: 16px !important;
  }
  ${MENU} .contextual-menu-item__icon-container svg { fill: currentColor !important; }`,
  { cssOrigin: 'user' },
);
const LOOKS = ['ink', 'paper', 'font', 'place', 'width', 'room', 'arrow', 'family'];
/** Whether what is under a list is dark: a film always is, else the first colour behind it. */
const onDark = (s) => {
  const at = s.getBoundingClientRect();
  const [x, y] = [at.left + at.width / 2, at.top + at.height / 2];
  const roots = [document, s.getRootNode()];
  for (const root of roots) {
    for (const v of root.querySelectorAll('video')) {
      const r = v.getBoundingClientRect();
      if (x > r.left && x < r.right && y > r.top && y < r.bottom) return true;
    }
  }
  for (let n = s.parentNode; n; n = n.parentNode ?? n.host) {
    if (!(n instanceof Element)) continue;
    const c = getComputedStyle(n).backgroundColor.match(/^rgba?\((\d+), (\d+), (\d+)(?:, ([\d.]+))?\)$/);
    if (c && Number(c[4] ?? 1) > 0.5) return 0.299 * c[1] + 0.587 * c[2] + 0.114 * c[3] < 128;
  }
  return getComputedStyle(document.documentElement).colorScheme === 'dark';
};
const GAP = 6;
const listOf = (e) => {
  const s = e.composedPath().find((n) => n instanceof HTMLSelectElement);
  return s && !s.multiple && s.size < 2 && !s.disabled ? s : null;
};
const plainList = (s) => {
  s.removeAttribute(LIST);
  for (const name of LOOKS) s.style.removeProperty(`--brujula-list-${name}`);
};
let last = null;
const openList = (e) => {
  const s = e.isTrusted && listOf(e);
  if (!s || s.hasAttribute(LIST)) return;
  const now = getComputedStyle(s);
  const at = s.getBoundingClientRect();
  const [w, h] = [document.documentElement.clientWidth, innerHeight];
  const up = at.top > h - at.bottom;
  const left = at.left + at.right < w;
  const place = [
    up ? 'auto' : `${at.bottom + GAP}px`,
    left ? 'auto' : `${Math.max(0, w - at.right)}px`,
    up ? `${h - at.top + GAP}px` : 'auto',
    left ? `${Math.max(0, at.left)}px` : 'auto',
  ].join(' ');
  const looks = [now.color, now.backgroundColor, now.font, place, `${at.width}px`,
    `${Math.min(h * 0.6, (up ? at.top : h - at.bottom) - 3 * GAP)}px`,
    now.appearance === 'none' ? 'none' : 'block',
    // A control has a letter of its own unless told otherwise; the one around it is the page's.
    getComputedStyle(s.parentElement ?? s.getRootNode().host).fontFamily];
  LOOKS.forEach((name, i) => s.style.setProperty(`--brujula-list-${name}`, looks[i]));
  last = s;
  s.setAttribute(LIST, onDark(s) ? 'dark' : 'light');
  // Heard on the list itself: inside a component these do not reach the window. Once the page has
  // been told what was chosen, the list is as it was.
  const done = new AbortController();
  const end = () => { done.abort(); plainList(s); };
  s.addEventListener('change', () => setTimeout(end, 0), { signal: done.signal });
  s.addEventListener('focusout', (f) => { if (!s.contains(f.relatedTarget)) end(); }, { signal: done.signal });
};
window.addEventListener('pointerdown', openList, true);
window.addEventListener('keydown', (e) => {
  // An empty list does not take the focus, so the one that is open is remembered.
  const s = e.key === 'Escape' && last?.matches(':open') ? last : listOf(e);
  if (e.key === 'Escape' && s?.matches(':open')) {
    // It closes the list and nothing else: the page would take it as leaving the video.
    e.preventDefault();
    e.stopImmediatePropagation();
    plainList(s);
    s.focus();
  } else if (e.key !== 'Escape' && e.key !== 'Tab') {
    openList(e);
  }
}, true);

if (window.isSecureContext && /^https?:$/.test(location.protocol)) {
  contextBridge.executeInMainWorld({ func: PAGE_SCRIPT, args: [true] });

  const reply = (id, o) =>
    document.dispatchEvent(new CustomEvent('brujula-wa-reply', { detail: JSON.stringify({ id, ...o }) }));
  const allowed = (kind) => {
    const policy = document.featurePolicy;
    return !policy || policy.allowsFeature(`publickey-credentials-${kind}`);
  };

  document.addEventListener('brujula-wa', (e) => {
    let m;
    try { m = JSON.parse(e.detail); } catch (_) { return; }
    if (!m || typeof m.id !== 'string' || !ID.test(m.id)) return;
    const refuse = (err, msg) => reply(m.id, { err, msg });
    if (m.kind !== 'create' && m.kind !== 'get') { refuse('TypeError', 'Unknown request.'); return; }
    if (typeof m.options !== 'string' || m.options.length > MAX) { refuse('TypeError', 'The options are too large.'); return; }
    // A frame of another site needs the leave of the page it is in.
    if (!allowed(m.kind)) { refuse('NotAllowedError', 'This frame may not use passkeys.'); return; }
    // The person has to have used the page: a page that was just opened cannot ask by itself.
    if (!navigator.userActivation.hasBeenActive) { refuse('NotAllowedError', 'The page has not been used yet.'); return; }
    ipcRenderer.invoke('brujula-wa', { rid: m.id, kind: m.kind, options: m.options }).then(
      (a) => reply(m.id, a && (a.ok || a.err) ? a : { err: 'NotAllowedError' }),
      () => refuse('NotAllowedError', 'The operation was not allowed.'),
    );
  });
  document.addEventListener('brujula-wa-cancel', (e) => {
    if (typeof e.detail === 'string' && ID.test(e.detail)) ipcRenderer.send('brujula-wa-cancel', e.detail);
  });
}

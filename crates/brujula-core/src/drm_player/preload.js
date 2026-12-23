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
// part of the page, so a list gets that one while it is open, with the colours the page gave it. It
// stays where it opened: the controls of a player hide, and would take the list with them.
const LIST = 'data-brujula-list';
webFrame.insertCSS(
  `select[${LIST}], select[${LIST}]::picker(select) { appearance: base-select !important; }
  select[${LIST}] {
    align-items: center !important;
    color: var(--brujula-list-ink) !important;
    background-color: var(--brujula-list-paper) !important;
    font: var(--brujula-list-font) !important;
  }
  select[${LIST}]::picker(select) {
    position: fixed !important;
    position-area: none !important;
    inset: var(--brujula-list-place) !important;
    margin: 0 !important;
    min-width: var(--brujula-list-width) !important;
    max-height: var(--brujula-list-room) !important;
  }`,
  { cssOrigin: 'user' },
);
const LOOKS = ['ink', 'paper', 'font', 'place', 'width', 'room'];
const listOf = (e) => {
  const s = e.composedPath().find((n) => n instanceof HTMLSelectElement);
  return s && !s.multiple && s.size < 2 && !s.disabled ? s : null;
};
const plainList = (s) => {
  s.removeAttribute(LIST);
  for (const name of LOOKS) s.style.removeProperty(`--brujula-list-${name}`);
};
const openList = (e) => {
  const s = e.isTrusted && listOf(e);
  if (!s || s.hasAttribute(LIST)) return;
  const now = getComputedStyle(s);
  const at = s.getBoundingClientRect();
  const [w, h] = [document.documentElement.clientWidth, innerHeight];
  const up = at.top > h - at.bottom;
  const left = at.left + at.right < w;
  const place = [
    up ? 'auto' : `${at.bottom}px`,
    left ? 'auto' : `${Math.max(0, w - at.right)}px`,
    up ? `${h - at.top}px` : 'auto',
    left ? `${Math.max(0, at.left)}px` : 'auto',
  ].join(' ');
  const looks = [now.color, now.backgroundColor, now.font, place, `${at.width}px`,
    `${Math.min(h * 0.6, (up ? at.top : h - at.bottom) - 8)}px`];
  LOOKS.forEach((name, i) => s.style.setProperty(`--brujula-list-${name}`, looks[i]));
  s.setAttribute(LIST, '');
  // Heard on the list itself: inside a component these do not reach the window. Once the page has
  // been told what was chosen, the list is as it was.
  const done = new AbortController();
  const end = () => { done.abort(); plainList(s); };
  s.addEventListener('change', () => setTimeout(end, 0), { signal: done.signal });
  s.addEventListener('focusout', (f) => { if (!s.contains(f.relatedTarget)) end(); }, { signal: done.signal });
};
window.addEventListener('pointerdown', openList, true);
window.addEventListener('keydown', (e) => {
  const s = listOf(e);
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

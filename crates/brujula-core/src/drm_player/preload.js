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
// part of the page, so a list gets that one while it is open, with the colours the page gave it.
const LIST = 'data-brujula-list';
webFrame.insertCSS(
  `select[${LIST}], select[${LIST}]::picker(select) { appearance: base-select !important; }
  select[${LIST}] {
    align-items: center !important;
    color: var(--brujula-list-ink) !important;
    background-color: var(--brujula-list-paper) !important;
    font: var(--brujula-list-font) !important;
  }
  select[${LIST}]::picker(select) { max-height: 60vh; }`,
  { cssOrigin: 'user' },
);
const listOf = (e) => {
  const s = e.composedPath().find((n) => n instanceof HTMLSelectElement);
  return s && !s.multiple && s.size < 2 && !s.disabled ? s : null;
};
const plainList = (s) => {
  s.removeAttribute(LIST);
  for (const name of ['ink', 'paper', 'font']) s.style.removeProperty(`--brujula-list-${name}`);
};
const openList = (e) => {
  const s = e.isTrusted && listOf(e);
  if (!s || s.hasAttribute(LIST)) return;
  const now = getComputedStyle(s);
  s.style.setProperty('--brujula-list-ink', now.color);
  s.style.setProperty('--brujula-list-paper', now.backgroundColor);
  s.style.setProperty('--brujula-list-font', now.font);
  s.setAttribute(LIST, '');
};
window.addEventListener('pointerdown', openList, true);
window.addEventListener('keydown', openList, true);
window.addEventListener('focusout', (e) => {
  const s = listOf(e);
  if (s && !s.contains(e.relatedTarget)) plainList(s);
}, true);
// Something was chosen: once the page has been told, the list is as it was.
window.addEventListener('change', (e) => {
  const s = listOf(e);
  if (s) setTimeout(() => plainList(s), 0);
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

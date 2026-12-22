// SPDX-License-Identifier: GPL-3.0-or-later
// Passkeys in Brújula's DRM player. The engine of the player has no QR dialog of its own, so the
// pages in it get the same WebAuthn objects as in any other tab of Brújula (passkeys_main.js, put
// in place of PAGE_SCRIPT when this file is written) and Brújula shows the code. This half runs
// in a world the page cannot see. Who asks is not said here: embed.js takes it from the frame.
const { contextBridge, ipcRenderer } = require('electron');

const MAX = 64 * 1024;
const ID = /^[a-z0-9]{8,80}$/;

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

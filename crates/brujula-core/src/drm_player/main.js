// SPDX-License-Identifier: AGPL-3.0-or-later
// Brújula's DRM player: one window with the site and nothing else. It runs inside the Electron
// build that carries Widevine (castLabs), which Brújula downloads the first time it is asked.
// Usage: electron main.js <https address>
const { app, BrowserWindow, session, components, shell } = require('electron');

const web = (u) => {
  try {
    const p = new URL(u).protocol;
    return p === 'https:' || p === 'http:';
  } catch (_) {
    return false;
  }
};

const start = process.argv.slice(1).filter((a) => web(a)).pop() || 'about:blank';
// Sites decide what to offer by the browser they see: present it as the Chrome it is built on.
const UA = `Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/${process.versions.chrome} Safari/537.36`;
const ALLOWED = new Set(['fullscreen', 'mediaKeySystem', 'clipboard-sanitized-write']);

if (!app.requestSingleInstanceLock()) {
  app.quit();
} else {
  let win = null;

  app.on('second-instance', (_event, argv) => {
    const next = argv.slice(1).filter((a) => web(a)).pop();
    if (!win) return;
    if (win.isMinimized()) win.restore();
    win.focus();
    if (next) win.loadURL(next, { userAgent: UA });
  });

  app.whenReady().then(async () => {
    try {
      // Widevine is fetched and updated here, by castLabs' component updater.
      await components.whenReady();
    } catch (e) {
      console.error('[brujula-drm] Widevine could not be prepared:', String(e));
    }
    const ses = session.fromPartition('persist:drm');
    ses.setUserAgent(UA);
    ses.setPermissionRequestHandler((_wc, permission, callback) => callback(ALLOWED.has(permission)));
    ses.setPermissionCheckHandler((_wc, permission) => ALLOWED.has(permission));

    win = new BrowserWindow({
      width: 1280,
      height: 800,
      title: 'Brújula',
      autoHideMenuBar: true,
      webPreferences: { session: ses, contextIsolation: true, nodeIntegration: false, sandbox: true },
    });
    const wc = win.webContents;
    // Logins often open a pop-up; anything that is not a web address stays out.
    wc.setWindowOpenHandler(({ url }) => (web(url) ? { action: 'allow' } : { action: 'deny' }));
    wc.on('will-navigate', (event, url) => {
      if (!web(url)) {
        event.preventDefault();
        if (/^(mailto|tel):/i.test(url)) shell.openExternal(url);
      }
    });
    win.loadURL(start, { userAgent: UA });
  });

  app.on('window-all-closed', () => app.quit());
}

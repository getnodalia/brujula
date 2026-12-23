// SPDX-License-Identifier: GPL-3.0-or-later
// Brújula's DRM player inside a tab. It has no window: every page is drawn off screen, its
// pictures go to files Brújula made in memory, and the mouse and the keyboard come from Brújula.
// Runs inside the Electron build that carries Widevine (castLabs).
//
// Brújula writes one JSON object per line to stdin; the answers go to stdout the same way, after
// the mark `@brujula `, so nothing else printed there can be taken for one.
const { app, BrowserWindow, ipcMain, nativeImage, session, components, shell } = require('electron');
const fs = require('fs');
const path = require('path');
const readline = require('readline');

const web = (u) => {
  try {
    const p = new URL(u).protocol;
    return p === 'https:' || p === 'http:';
  } catch (_) {
    return false;
  }
};
// Where the pictures go: a folder of Brújula's that only this user can read. It is emptied at the
// end, so nothing with another name is taken for it.
const frames = path.resolve(process.env.BRUJULA_DRM_FRAMES || '');
if (!/^brujula-drm-\d+-\d+$/.test(path.basename(frames))) app.exit(1);
/** Opens a web address, and nothing else, in a page. */
const go = (wc, url) => {
  if (web(url)) wc.loadURL(new URL(url).href, { userAgent: UA }).catch(() => {});
};
const say = (o) => process.stdout.write(`@brujula ${JSON.stringify(o)}\n`);

// Sites decide what to offer by the browser they see: present it as the Chrome it is built on.
const UA = `Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/${process.versions.chrome.split('.')[0]}.0.0.0 Safari/537.36`;
const ALLOWED = new Set(['fullscreen', 'mediaKeySystem', 'clipboard-sanitized-write']);
const SLOTS = 2;
const FPS = 60;

// Brújula went away: leave. Anything else that breaks is written down, not shown in a dialog.
process.stdout.on('error', () => app.exit(1));
process.on('uncaughtException', (e) => {
  if (e.code === 'EPIPE') app.exit(1);
  else console.error('[brujula-drm]', String(e));
});

app.commandLine.appendSwitch('autoplay-policy', 'no-user-gesture-required');
// Off screen, Electron gives no mouse and no keys to a frame that lives in another process, and
// many logins (Apple's among them) are a frame of another site. So the frames of a page share its
// process, which stays in its sandbox; one site still cannot read another.
app.commandLine.appendSwitch('disable-site-isolation-trials');

/** Tabs by id: the page and the pop-ups over it (a login), the last one in front. */
const tabs = new Map();

function sessionFor(isPrivate) {
  const ses = session.fromPartition(isPrivate ? 'private' : 'persist:drm');
  if (!ses.brujulaReady) {
    ses.brujulaReady = true;
    ses.setUserAgent(UA);
    ses.setPermissionRequestHandler((_wc, permission, callback) => callback(ALLOWED.has(permission)));
    ses.setPermissionCheckHandler((_wc, permission) => ALLOWED.has(permission));
    // Nothing is downloaded from here.
    ses.on('will-download', (event) => event.preventDefault());
  }
  return ses;
}

class Tab {
  constructor(id, o) {
    this.id = id;
    this.w = o.w;
    this.h = o.h;
    this.scale = o.scale;
    this.isPrivate = !!o.private;
    this.shown = true;
    this.muted = false;
    this.stack = [];
    this.busy = new Array(SLOTS).fill(false);
    this.waiting = null;
    this.files = [];
    for (let i = 0; i < SLOTS; i += 1) {
      this.files.push(fs.openSync(path.join(frames, `${id}-${i}`), 'w', 0o600));
    }
    const win = new BrowserWindow(this.options());
    this.add(win);
    go(win.webContents, o.url);
  }

  // A pop-up is an ordinary window that is never shown: Electron does not draw off screen the
  // ones a page opens.
  options(popup = false) {
    return {
      show: false,
      width: this.w,
      height: this.h,
      frame: false,
      backgroundColor: '#ffffff', // What a page that says nothing gets in any browser.
      webPreferences: {
        session: sessionFor(this.isPrivate),
        contextIsolation: true,
        nodeIntegration: false,
        sandbox: true,
        // Passkeys: see preload.js. Logins often live in a frame.
        preload: path.join(__dirname, 'preload.js'),
        nodeIntegrationInSubFrames: true,
        backgroundThrottling: false,
        disableHtmlFullscreenWindowResize: true,
        ...(popup ? {} : { offscreen: { deviceScaleFactor: this.scale } }),
      },
    };
  }

  get win() {
    return this.stack[this.stack.length - 1];
  }

  get wc() {
    const w = this.win;
    return w && !w.isDestroyed() ? w.webContents : null;
  }

  add(win) {
    if (this.wc) this.draw(false);
    this.stack.push(win);
    const wc = win.webContents;
    const front = () => this.win === win;
    if (wc.isOffscreen()) wc.setFrameRate(FPS);
    else this.draw(this.shown);
    wc.setAudioMuted(this.muted);
    // A window that is never shown never has the focus, and a page without it is told of none:
    // menus that open or stay open by the focus did nothing.
    try {
      wc.debugger.attach('1.3');
      wc.debugger.sendCommand('Emulation.setFocusEmulationEnabled', { enabled: true }).catch(() => {});
    } catch (_) {
      // The page works all the same, without those menus.
    }
    // Without a screen a new window starts at one pixel, whatever it was asked.
    win.setContentSize(this.w, this.h);
    wc.on('paint', (_event, _dirty, image) => {
      // Nothing to see before the first page.
      if (front() && wc.getURL()) this.paint(image);
    });
    // Logins often open a pop-up: it is drawn in place of the page until it closes. A link that
    // asks for a tab gets one of Brújula's.
    wc.setWindowOpenHandler(({ url, disposition }) => {
      if (web(url) && disposition !== 'new-window') {
        say({ id: this.id, ev: 'open', url });
        return { action: 'deny' };
      }
      return web(url) || url === 'about:blank'
        ? { action: 'allow', overrideBrowserWindowOptions: this.options(true) }
        : { action: 'deny' };
    });
    wc.on('did-create-window', (child) => this.add(child));
    wc.on('will-navigate', (event, url) => {
      if (web(url)) return;
      event.preventDefault();
      if (/^(mailto|tel):/i.test(url)) shell.openExternal(url);
    });
    const where = () => {
      if (!front() || win.isDestroyed()) return;
      const h = wc.navigationHistory;
      say({ id: this.id, ev: 'page', url: wc.getURL(), title: wc.getTitle(), back: h.canGoBack() || this.stack.length > 1, forward: h.canGoForward() });
    };
    win.brujulaWhere = where;
    wc.on('did-navigate', () => { if (front() && this.shown && wc.isOffscreen()) wc.invalidate(); });
    for (const e of ['did-navigate', 'did-navigate-in-page', 'page-title-updated']) wc.on(e, where);
    wc.on('did-start-loading', () => front() && say({ id: this.id, ev: 'loading', on: true }));
    wc.on('did-stop-loading', () => {
      if (!front()) return;
      say({ id: this.id, ev: 'loading', on: false });
      where();
    });
    wc.on('did-fail-load', (_e, code, why, url, main) => {
      if (main && code !== -3) say({ id: this.id, ev: 'failed', why: String(why || code), url });
    });
    wc.on('render-process-gone', (_e, d) => say({ id: this.id, ev: 'failed', why: d.reason }));
    wc.on('page-favicon-updated', (_e, urls) => { if (front()) this.icon(wc, urls).catch(() => {}); });
    wc.on('cursor-changed', (_e, type) => front() && say({ id: this.id, ev: 'cursor', type }));
    wc.on('enter-html-full-screen', () => say({ id: this.id, ev: 'fullscreen', on: true }));
    wc.on('leave-html-full-screen', () => say({ id: this.id, ev: 'fullscreen', on: false }));
    wc.on('audio-state-changed', (e) => say({ id: this.id, ev: 'audible', on: !!e.audible }));
    win.on('closed', () => {
      this.stack = this.stack.filter((w) => w !== win);
      if (tabs.get(this.id) !== this) return;
      if (!this.wc) {
        say({ id: this.id, ev: 'closed' });
        return;
      }
      this.resize(this.w, this.h);
      this.win.brujulaWhere();
      this.draw(this.shown);
    });
  }

  // A picture is written only to a file Brújula is not reading. While both are in use the
  // newest one waits, so the last picture of a page that stops moving is never lost.
  paint(image) {
    const slot = this.busy.indexOf(false);
    if (slot < 0) {
      this.waiting = image;
      return;
    }
    this.waiting = null;
    const size = image.getSize(1);
    const data = image.toBitmap();
    const h = size.height;
    const w = h > 0 ? data.length / 4 / h : 0;
    if (!Number.isInteger(w) || w < 1) return;
    this.busy[slot] = true;
    fs.writeSync(this.files[slot], data, 0, data.length, 0);
    const scale = this.win.webContents.isOffscreen() ? this.scale : h / this.h;
    say({ id: this.id, ev: 'frame', slot, w, h, scale });
  }

  // The icon of the site goes as a small PNG whatever it was.
  async icon(wc, urls) {
    for (const url of urls.filter((u) => web(u) || /^data:image\//.test(u)).slice(0, 4)) {
      try {
        const got = await wc.session.fetch(url, { signal: AbortSignal.timeout(8000) });
        const data = Buffer.from(await got.arrayBuffer());
        const image = nativeImage.createFromBuffer(data);
        if (got.ok && data.length < 1024 * 1024 && !image.isEmpty()) {
          const png = image.resize({ width: 32, height: 32, quality: 'best' }).toPNG();
          say({ id: this.id, ev: 'icon', png: png.toString('base64') });
          return;
        }
      } catch (_) {
        // The next one may do.
      }
    }
  }

  ack(slot) {
    this.busy[slot] = false;
    if (this.waiting) this.paint(this.waiting);
  }

  resize(w, h) {
    this.w = w;
    this.h = h;
    if (this.win && !this.win.isDestroyed()) this.win.setContentSize(w, h);
  }

  show(on) {
    this.shown = on;
    this.draw(on); // Hidden, the sound goes on and nothing is drawn.
  }

  // Starts or stops the pictures of the window in front.
  draw(on) {
    const wc = this.wc;
    if (!wc) return;
    if (!wc.isOffscreen()) {
      wc.endFrameSubscription();
      if (on) {
        wc.beginFrameSubscription((image) => { if (this.wc === wc) this.paint(image); });
        wc.invalidate();
      }
    } else if (on) {
      wc.startPainting();
      wc.invalidate();
    } else {
      wc.stopPainting();
    }
  }

  close() {
    tabs.delete(this.id);
    for (const w of this.stack.slice().reverse()) if (!w.isDestroyed()) w.destroy();
    for (const f of this.files) fs.closeSync(f);
    for (let i = 0; i < SLOTS; i += 1) fs.rmSync(path.join(frames, `${this.id}-${i}`), { force: true });
  }

  run(o) {
    const wc = this.wc;
    if (o.op === 'ack') return this.ack(o.slot);
    if (o.op === 'close') return this.close();
    if (!wc) return undefined;
    switch (o.op) {
      case 'load': return go(wc, o.url);
      case 'back':
        if (wc.navigationHistory.canGoBack()) wc.navigationHistory.goBack();
        else if (this.stack.length > 1) this.win.close();
        return undefined;
      case 'forward': return wc.navigationHistory.goForward();
      case 'reload': return wc.reload();
      case 'size': return this.resize(o.w, o.h);
      case 'show': return this.show(o.on);
      case 'focus': return o.on ? wc.focus() : undefined;
      case 'mute':
        this.muted = o.on;
        this.stack.forEach((w) => w.webContents.setAudioMuted(o.on));
        return undefined;
      case 'zoom': return wc.setZoomFactor(o.factor);
      case 'input': return wc.sendInputEvent(o.event);
      case 'paste': return void wc.insertText(o.text).catch(() => {});
      case 'edit': return ['undo', 'redo', 'selectAll'].includes(o.what) ? wc[o.what]() : undefined;
      case 'copy':
        return void wc.executeJavaScript('String(getSelection())', true)
          .then((text) => { if (text) say({ id: this.id, ev: 'copied', text }); if (o.cut) wc.delete(); })
          .catch(() => {});
      case 'passkey': {
        const asked = passkeys.get(o.rid);
        passkeys.delete(o.rid);
        return asked ? asked.done(o.answer) : undefined;
      }
      case 'unfullscreen':
        return void wc.executeJavaScript('document.exitFullscreen()', true).catch(() => {});
      default: return undefined;
    }
  }
}

/** The passkeys asked for and not answered yet, by the name of the request. */
const passkeys = new Map();
const tabOf = (wc) => [...tabs.values()].find((t) => t.wc === wc);

// The origin comes from the frame itself, never from what the page says.
ipcMain.handle('brujula-wa', (event, m) => {
  const frame = event.senderFrame;
  const tab = tabOf(event.sender);
  if (!frame || !tab || passkeys.has(m.rid)) return { err: 'NotAllowedError' };
  return new Promise((done) => {
    passkeys.set(m.rid, { done, wc: event.sender });
    say({ id: tab.id, ev: 'passkey', rid: m.rid, type: m.kind, options: m.options, origin: frame.origin, top: event.sender.mainFrame.origin });
  });
});
ipcMain.on('brujula-wa-cancel', (event, rid) => {
  const asked = passkeys.get(rid);
  const tab = tabOf(event.sender);
  if (asked && tab && asked.wc === event.sender) say({ id: tab.id, ev: 'passkey-cancel', rid });
});

app.on('window-all-closed', () => {}); // Brújula says when to leave, closing stdin.

app.whenReady().then(async () => {
  let widevine = '';
  try {
    // Widevine is fetched and updated here, by castLabs' component updater.
    await components.whenReady();
  } catch (e) {
    widevine = String(e);
  }
  say({ ev: 'ready', widevine });
  const input = readline.createInterface({ input: process.stdin });
  input.on('line', (line) => {
    try {
      const o = JSON.parse(line);
      if (o.op === 'open') {
        // The number names the files of the tab: it has to be one.
        const id = Number(o.id);
        if (web(o.url) && Number.isSafeInteger(id) && id >= 0 && !tabs.has(id)) {
          tabs.set(id, new Tab(id, o));
        }
      } else {
        const tab = tabs.get(o.id);
        if (tab) tab.run(o);
      }
    } catch (e) {
      console.error('[brujula-drm]', String(e));
    }
  });
  input.on('close', async () => {
    // The sessions of the sites are written before leaving, or a login made just now is lost.
    const ses = session.fromPartition('persist:drm');
    ses.flushStorageData();
    const late = new Promise((done) => { setTimeout(done, 2000); });
    await Promise.race([ses.cookies.flushStore().catch(() => {}), late]);
    for (const tab of [...tabs.values()]) tab.close();
    fs.rmSync(frames, { recursive: true, force: true });
    app.exit(0);
  });
});

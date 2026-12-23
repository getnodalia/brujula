// SPDX-License-Identifier: GPL-3.0-or-later
//! Giving files to a page: the file picker, and files dropped or pasted from another app.
//!
//! WebKitGTK shows pages an empty list when files are dropped or pasted on them (its port turns file access
//! off in `DataTransfer::allowsFileAccess`, see <https://webkit.org/b/271957>). Brújula takes the
//! drop or the paste itself, reads exactly those files, and hands them to the page as the events
//! any other browser sends. Nothing else of the disk is reachable from the page.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use base64::Engine;
use nodalia_gtk::gtk::prelude::*;
use nodalia_gtk::gtk::{self, gdk, gio, glib};
use webkit6::prelude::*;
use webkit6::WebView;

use crate::dialogs;

/// The most that is handed over in one drop: the files travel through memory.
const DROP_LIMIT: u64 = 100 * 1024 * 1024;

/// Rebuilds the files in the page, for the two scripts under it. The entry WebKit makes for a file
/// that is not on the disk has no contents («Path does not exist»), and sites that look for folders
/// among what is dropped read the files through it: each item gets an entry that gives its file.
const FILES_JS: &str = r#"
const list = JSON.parse(files).map(f => {
  const raw = atob(f.data), bytes = new Uint8Array(raw.length);
  for (let i = 0; i < raw.length; i++) bytes[i] = raw.charCodeAt(i);
  return new File([bytes], f.name, {type: f.type, lastModified: f.modified});
});
const transfer = new DataTransfer();
for (const f of list) transfer.items.add(f);
const entries = list.map((f, i) => {
  const entry = {
    isFile: true, isDirectory: false, name: f.name, fullPath: '/' + f.name, filesystem: null,
    file: ok => { setTimeout(() => ok(f)); },
    getParent: (ok, no) => { if (no) setTimeout(() => no(new DOMException('', 'NotFoundError'))); },
  };
  const item = transfer.items[i];
  Object.defineProperty(item, 'webkitGetAsEntry', {value: () => entry, configurable: true});
  return item;
});
"#;

/// Sends the paste to whatever has the focus.
const PASTE_JS: &str = r#"
let el = document.activeElement || document.body;
while (el.shadowRoot && el.shadowRoot.activeElement) el = el.shadowRoot.activeElement;
return !el.dispatchEvent(new ClipboardEvent('paste', {
  bubbles: true, cancelable: true, composed: true, clipboardData: transfer,
}));
"#;

/// Sends the drag events where the files were let go. The place is looked up again after
/// `dragenter`, since pages like WhatsApp Web put a «drop here» layer on top when it starts.
const DROP_JS: &str = r#"
const px = Number(x), py = Number(y);
const at = () => {
  let el = document.elementFromPoint(px, py) || document.body;
  while (el && el.shadowRoot) {
    const inner = el.shadowRoot.elementFromPoint(px, py);
    if (!inner || inner === el) break;
    el = inner;
  }
  return el;
};
const send = (el, type) => el.dispatchEvent(new DragEvent(type, {
  bubbles: true, cancelable: true, composed: true,
  clientX: px, clientY: py, dataTransfer: transfer,
}));
let el = at();
const input = el.closest && el.closest('input[type=file]');
if (input && !input.disabled) {
  const mine = new DataTransfer();
  for (const f of input.multiple ? list : list.slice(0, 1)) mine.items.add(f);
  input.files = mine.files;
  input.dispatchEvent(new Event('input', {bubbles: true}));
  input.dispatchEvent(new Event('change', {bubbles: true}));
  return true;
}
send(el, 'dragenter');
send(el, 'dragover');
let taken = false;
// A slow page may need a moment to put its layer up.
for (let i = 0; i < 5 && !taken; i++) {
  await new Promise(r => setTimeout(r, 200));
  const now = at();
  if (now !== el) { send(now, 'dragenter'); send(el, 'dragleave'); el = now; }
  taken = !send(el, 'dragover');
}
send(el, taken ? 'drop' : 'dragleave');
return taken && entries.length > 0;
"#;

/// Connects the picker, the drop and the paste of files to `view`.
pub fn connect(view: &WebView) {
    connect_picker(view);
    connect_drop(view);
    connect_paste(view);
}

fn connect_picker(view: &WebView) {
    view.connect_run_file_chooser(|view, request| {
        let dialog = gtk::FileDialog::builder().modal(true).build();
        let many = request.selects_multiple();
        dialog.set_title(if many {
            "Elegir archivos"
        } else {
            "Elegir un archivo"
        });
        if let Some(wanted) = request.mime_types_filter() {
            wanted.set_name(Some("Archivos que admite el sitio"));
            let all = gtk::FileFilter::new();
            all.set_name(Some("Todos los archivos"));
            all.add_pattern("*");
            let filters = gio::ListStore::new::<gtk::FileFilter>();
            filters.append(&wanted);
            filters.append(&all);
            dialog.set_filters(Some(&filters));
            dialog.set_default_filter(Some(&wanted));
        }
        let window = view.root().and_downcast::<gtk::Window>();
        let request = request.clone();
        let view = view.downgrade();
        glib::spawn_future_local(async move {
            let what = if many { Pick::Files } else { Pick::File };
            let chosen = pick(&dialog, window.as_ref(), what).await;
            match chosen {
                Ok(files) => {
                    let paths: Vec<String> = files
                        .iter()
                        .filter_map(|f| f.path())
                        .filter_map(|p| p.to_str().map(str::to_owned))
                        .collect();
                    if paths.is_empty() {
                        request.cancel();
                        return;
                    }
                    let paths: Vec<&str> = paths.iter().map(String::as_str).collect();
                    request.select_files(&paths);
                }
                Err(e) => {
                    request.cancel();
                    // Closing the picker is an answer; anything else must not pass in silence.
                    if !e.matches(gtk::DialogError::Dismissed)
                        && !e.matches(gtk::DialogError::Cancelled)
                    {
                        eprintln!("brujula: el selector de archivos no se abrió: {e}");
                        if let Some(view) = view.upgrade() {
                            dialogs::notice(
                                &view,
                                "No se pudo abrir el selector de archivos",
                                &format!("El escritorio respondió: {}", e.message()),
                            );
                        }
                    }
                }
            }
        });
        true
    });
}

/// Whether the desktop turned the picker down without showing it. GTK reports a desktop that has
/// none as if the user had closed it, only at once: nobody closes a window that fast.
fn never_shown(e: &glib::Error, after: Duration) -> bool {
    after < Duration::from_millis(400) || e.matches(gtk::DialogError::Failed)
}

/// What a picker is opened for.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Pick {
    File,
    Files,
    Folder,
    Save,
}

/// Opens the picker of the desktop, and Brújula's own if the desktop has none that works.
///
/// # Errors
///
/// `gtk::DialogError::Dismissed` or `Cancelled` when the user closed it.
pub async fn pick(
    dialog: &gtk::FileDialog,
    window: Option<&gtk::Window>,
    what: Pick,
) -> Result<Vec<gio::File>, glib::Error> {
    let asked = Instant::now();
    let chosen = match what {
        Pick::File => dialog.open_future(window).await.map(|f| vec![f]),
        Pick::Files => dialog
            .open_multiple_future(window)
            .await
            .map(|l| files_of(&l)),
        Pick::Folder => dialog.select_folder_future(window).await.map(|f| vec![f]),
        Pick::Save => dialog.save_future(window).await.map(|f| vec![f]),
    };
    match chosen {
        Err(e) if never_shown(&e, asked.elapsed()) => {
            eprintln!("brujula: el selector del escritorio no se abrió ({e}); va el propio");
            own_picker(dialog, window, what).await
        }
        other => other,
    }
}

/// [`pick`] for one file or folder, told to `done` with its path once chosen.
pub fn pick_path(
    dialog: gtk::FileDialog,
    window: &impl IsA<gtk::Window>,
    what: Pick,
    done: impl FnOnce(PathBuf) + 'static,
) {
    let window = window.clone().upcast::<gtk::Window>();
    glib::spawn_future_local(async move {
        let chosen = pick(&dialog, Some(&window), what).await;
        if let Some(path) = chosen.ok().and_then(|l| l.first().and_then(|f| f.path())) {
            done(path);
        }
    });
}

/// GTK's own picker, drawn by Brújula, for desktops whose picker does not work.
#[allow(deprecated)] // `FileDialog` always goes through the desktop; this is the one that does not.
async fn own_picker(
    asked: &gtk::FileDialog,
    window: Option<&gtk::Window>,
    what: Pick,
) -> Result<Vec<gio::File>, glib::Error> {
    let (action, accept) = match what {
        Pick::File | Pick::Files => (gtk::FileChooserAction::Open, "Abrir"),
        Pick::Folder => (gtk::FileChooserAction::SelectFolder, "Elegir"),
        Pick::Save => (gtk::FileChooserAction::Save, "Guardar"),
    };
    let title = asked.title();
    let dialog = gtk::FileChooserDialog::new(
        Some(title.as_str()),
        window,
        action,
        &[
            ("Cancelar", gtk::ResponseType::Cancel),
            (accept, gtk::ResponseType::Accept),
        ],
    );
    dialog.set_default_response(gtk::ResponseType::Accept);
    dialog.set_modal(true);
    dialog.set_select_multiple(what == Pick::Files);
    if let Some(folder) = asked.initial_folder() {
        // Without it, the picker starts where it always does.
        let _ = dialog.set_current_folder(Some(&folder));
    }
    if let Some(name) = asked.initial_name().filter(|_| what == Pick::Save) {
        dialog.set_current_name(&name);
    }
    if let Some(filters) = asked.filters() {
        for filter in filters.iter::<gtk::FileFilter>().filter_map(Result::ok) {
            dialog.add_filter(&filter);
        }
    }
    if let Some(filter) = asked.default_filter() {
        dialog.set_filter(&filter);
    }
    let answer = dialog.run_future().await;
    let files = files_of(&dialog.files());
    dialog.destroy();
    if answer == gtk::ResponseType::Accept && !files.is_empty() {
        Ok(files)
    } else {
        Err(glib::Error::new(gtk::DialogError::Dismissed, ""))
    }
}

fn files_of(list: &gio::ListModel) -> Vec<gio::File> {
    list.iter::<gio::File>().filter_map(Result::ok).collect()
}

fn connect_drop(view: &WebView) {
    let target = gtk::DropTarget::new(gdk::FileList::static_type(), gdk::DragAction::COPY);
    // Before WebKit's own target, which would take the drop and give the page nothing.
    target.set_propagation_phase(gtk::PropagationPhase::Capture);
    // What is dragged inside Brújula (a link, a picture, a tab) stays WebKit's.
    target.connect_accept(|_, drop| {
        drop.drag().is_none() && drop.formats().contains_type(gdk::FileList::static_type())
    });
    let weak = view.downgrade();
    target.connect_drop(move |_, value, x, y| {
        let Some(view) = weak.upgrade() else {
            return false;
        };
        let Ok(list) = value.get::<gdk::FileList>() else {
            return false;
        };
        let paths = local_paths(&list);
        if paths.is_empty() {
            return false;
        }
        hand_over(&view, paths, x, y);
        true
    });
    view.add_controller(target);
}

/// Ctrl+V with files, or with a picture alone (a screenshot), in the clipboard. Text, and
/// anything that comes with text, stays WebKit's.
fn connect_paste(view: &WebView) {
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let weak = view.downgrade();
    keys.connect_key_pressed(move |_, key, _, state| {
        let mods = state & gtk::accelerator_get_default_mod_mask();
        if mods != gdk::ModifierType::CONTROL_MASK || !matches!(key, gdk::Key::v | gdk::Key::V) {
            return glib::Propagation::Proceed;
        }
        let Some(view) = weak.upgrade() else {
            return glib::Propagation::Proceed;
        };
        let clipboard = view.clipboard();
        // What a page of Brújula copied is not files of the desktop.
        if clipboard.is_local() {
            return glib::Propagation::Proceed;
        }
        let formats = clipboard.formats();
        let has_files = formats.contain_mime_type("text/uri-list")
            || formats.contain_mime_type("application/vnd.portal.filetransfer");
        let picture = formats.contain_mime_type("image/png")
            && !formats.contain_mime_type("text/plain")
            && !formats.contain_mime_type("text/plain;charset=utf-8");
        if !has_files && !picture {
            return glib::Propagation::Proceed;
        }
        let page = view.uri();
        let weak = view.downgrade();
        glib::spawn_future_local(async move {
            let packed = if has_files {
                let paths = clipboard
                    .read_value_future(gdk::FileList::static_type(), glib::Priority::DEFAULT)
                    .await
                    .ok()
                    .and_then(|v| v.get::<gdk::FileList>().ok())
                    .map(|l| local_paths(&l))
                    .unwrap_or_default();
                if paths.is_empty() {
                    // Links, not files: the page gets the usual paste.
                    if let Some(view) = weak.upgrade() {
                        view.execute_editing_command(webkit6::EDITING_COMMAND_PASTE);
                    }
                    return;
                }
                gio::spawn_blocking(move || pack(&paths)).await
            } else {
                let Ok(Some(texture)) = clipboard.read_texture_future().await else {
                    return;
                };
                gio::spawn_blocking(move || pack_picture(&texture)).await
            };
            give(&weak, page, packed, PASTE_JS, 0.0, 0.0);
        });
        glib::Propagation::Stop
    });
    view.add_controller(keys);
}

fn local_paths(list: &gdk::FileList) -> Vec<PathBuf> {
    list.files().iter().filter_map(|f| f.path()).collect()
}

/// Reads the dropped files off the main thread and gives them to the page.
fn hand_over(view: &WebView, paths: Vec<PathBuf>, x: f64, y: f64) {
    let zoom = view.zoom_level().max(0.1);
    let page = view.uri();
    let view = view.downgrade();
    glib::spawn_future_local(async move {
        let packed = gio::spawn_blocking(move || pack(&paths)).await;
        give(&view, page, packed, DROP_JS, x / zoom, y / zoom);
    });
}

/// Runs `script` with the files, if `page` is still the one shown.
fn give(
    view: &glib::WeakRef<WebView>,
    page: Option<glib::GString>,
    packed: std::thread::Result<Result<String, String>>,
    script: &str,
    x: f64,
    y: f64,
) {
    let Some(view) = view.upgrade() else {
        return;
    };
    let packed = match packed {
        Ok(Ok(packed)) => packed,
        Ok(Err(why)) => {
            dialogs::notice(&view, "No se pudieron pasar los archivos al sitio", &why);
            return;
        }
        Err(_) => return,
    };
    // The page changed while the files were read: they were not meant for this one.
    if view.uri() != page {
        return;
    }
    let args = glib::VariantDict::new(None);
    args.insert("files", packed.as_str());
    args.insert("x", x.to_string().as_str());
    args.insert("y", y.to_string().as_str());
    view.call_async_javascript_function(
        &format!("{FILES_JS}{script}"),
        Some(&args.end()),
        None,
        None,
        gio::Cancellable::NONE,
        |result| {
            if let Err(e) = result {
                eprintln!("brujula: la página no recibió los archivos: {e}");
            }
        },
    );
}

/// A picture of the clipboard, as the PNG other browsers give.
fn pack_picture(texture: &gdk::Texture) -> Result<String, String> {
    let png = texture.save_to_png_bytes();
    if png.len() as u64 > DROP_LIMIT {
        return Err("La imagen es demasiado grande.".to_owned());
    }
    let modified = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|d| u64::try_from(d.as_millis()).ok())
        .unwrap_or_default();
    serde_json::to_string(&[serde_json::json!({
        "name": "image.png",
        "type": "image/png",
        "modified": modified,
        "data": base64::engine::general_purpose::STANDARD.encode(&png),
    })])
    .map_err(|e| e.to_string())
}

/// The files as the JSON `DROP_JS` reads. Folders are refused, and so is more than `DROP_LIMIT`.
fn pack(paths: &[PathBuf]) -> Result<String, String> {
    let mut left = DROP_LIMIT;
    let mut out = Vec::with_capacity(paths.len());
    for path in paths {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let (bytes, modified) = read_up_to(path, left).map_err(|e| match e {
            Refused::Folder => {
                format!("«{name}» no es un archivo. Suelta los archivos que hay dentro.")
            }
            Refused::TooBig => format!(
                "Pasan de {} MB. Usa el botón de adjuntar del sitio.",
                DROP_LIMIT / 1024 / 1024
            ),
            Refused::Io(e) => format!("«{name}»: {e}"),
        })?;
        left = left.saturating_sub(bytes.len() as u64);
        let head = bytes.get(..bytes.len().min(4096));
        let (kind, _) = gio::content_type_guess(Some(Path::new(&name)), head);
        out.push(serde_json::json!({
            "name": name,
            "type": gio::content_type_get_mime_type(&kind).map(|m| m.to_string()).unwrap_or_default(),
            "modified": modified,
            "data": base64::engine::general_purpose::STANDARD.encode(&bytes),
        }));
    }
    serde_json::to_string(&out).map_err(|e| e.to_string())
}

enum Refused {
    Folder,
    TooBig,
    Io(std::io::Error),
}

fn read_up_to(path: &Path, limit: u64) -> Result<(Vec<u8>, u64), Refused> {
    // Asked before opening: opening a pipe would wait for ever.
    let meta = std::fs::metadata(path).map_err(Refused::Io)?;
    if !meta.is_file() {
        return Err(Refused::Folder);
    }
    if meta.len() > limit {
        return Err(Refused::TooBig);
    }
    let modified = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .and_then(|d| u64::try_from(d.as_millis()).ok())
        .unwrap_or_default();
    let mut bytes = Vec::new();
    // One byte over the limit tells a file that grew since it was measured.
    std::fs::File::open(path)
        .map_err(Refused::Io)?
        .take(limit.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(Refused::Io)?;
    if bytes.len() as u64 > limit {
        return Err(Refused::TooBig);
    }
    Ok((bytes, modified))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picker_refused_at_once_is_not_taken_for_one_the_user_closed() {
        let closed = glib::Error::new(gtk::DialogError::Dismissed, "");
        assert!(never_shown(&closed, Duration::from_millis(3)));
        assert!(!never_shown(&closed, Duration::from_secs(2)));
        let failed = glib::Error::new(gtk::DialogError::Failed, "");
        assert!(never_shown(&failed, Duration::from_secs(25)));
    }

    #[test]
    fn a_file_is_packed_with_its_name_type_and_bytes() {
        let dir = std::env::temp_dir().join(format!("brujula-drop-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("nota «1».txt");
        std::fs::write(&file, b"hola").unwrap();
        let json: serde_json::Value =
            serde_json::from_str(&pack(std::slice::from_ref(&file)).unwrap()).unwrap();
        assert_eq!(json[0]["name"], "nota «1».txt");
        assert_eq!(json[0]["type"], "text/plain");
        assert_eq!(json[0]["data"], "aG9sYQ==");
        assert!(pack(std::slice::from_ref(&dir)).is_err());
        assert!(matches!(read_up_to(&file, 3), Err(Refused::TooBig)));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

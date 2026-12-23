use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

pub const MAX_RECENT: usize = 20;
pub const FILE_NAME: &str = "recent-folders.txt";
const EMPTY_SIDEBAR_MAX: usize = 10;

static JL_LOCK: Mutex<()> = Mutex::new(());
static JL_GEN: AtomicU64 = AtomicU64::new(0);
static UI_SEQ: AtomicU64 = AtomicU64::new(0);

fn file() -> PathBuf {
    crate::sys::data_dir().join(FILE_NAME)
}

fn is_root(s: &str) -> bool {
    if s == "/" || s == "\\" {
        return true;
    }
    let b = s.as_bytes();
    b.len() == 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/')
}

fn trim_trailing_seps(s: &str) -> &str {
    let mut t = s;
    while t.len() > 1 && (t.ends_with('/') || t.ends_with('\\')) {
        if is_root(t) {
            break;
        }
        t = &t[..t.len() - 1];
    }
    t
}

pub fn normalize(p: &Path) -> Option<PathBuf> {
    let resolved = std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let cleaned = crate::clean(resolved);
    let s = cleaned.to_string_lossy();
    if s.trim().is_empty() || s.chars().any(|c| c.is_control()) {
        return None;
    }
    let trimmed = trim_trailing_seps(&s);
    if trimmed.is_empty() {
        return None;
    }
    Some(PathBuf::from(trimmed))
}

pub fn key(p: &Path) -> String {
    let s = p.to_string_lossy().replace('\\', "/");
    let owned;
    let s: &str = if let Some(rest) = s.strip_prefix("//?/UNC/").or_else(|| s.strip_prefix("//?/unc/")) {
        owned = format!("//{rest}");
        &owned
    } else {
        s.strip_prefix("//?/").unwrap_or(&s)
    };
    let b = s.as_bytes();
    let norm = if b.len() == 2 && b[0].is_ascii_alphabetic() && b[1] == b':' {
        format!("{s}/")
    } else if s == "/" {
        "/".to_string()
    } else {
        let mut t = s;
        while t.len() > 1 && t.ends_with('/') {
            let tb = t.as_bytes();
            if tb.len() == 3 && tb[0].is_ascii_alphabetic() && tb[1] == b':' && tb[2] == b'/' {
                break;
            }
            t = &t[..t.len() - 1];
        }
        t.to_string()
    };
    if cfg!(windows) { norm.to_lowercase() } else { norm }
}

pub fn parse(text: &str) -> Vec<PathBuf> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for line in text.lines() {
        let raw = line.trim_end_matches('\r');
        if raw.trim().is_empty() || raw.chars().any(|c| c.is_control()) {
            continue;
        }
        let cleaned = trim_trailing_seps(raw);
        if cleaned.is_empty() {
            continue;
        }
        let p = PathBuf::from(cleaned);
        if seen.insert(key(&p)) {
            out.push(p);
            if out.len() >= MAX_RECENT {
                break;
            }
        }
    }
    out
}

pub fn render(items: &[PathBuf]) -> String {
    let mut out = String::new();
    for p in items.iter().take(MAX_RECENT) {
        let s: String = p.to_string_lossy().chars().filter(|c| !c.is_control()).collect();
        if s.trim().is_empty() {
            continue;
        }
        let t = trim_trailing_seps(&s);
        if !t.is_empty() {
            out.push_str(t);
            out.push('\n');
        }
    }
    out
}

pub fn display_name(p: &Path) -> String {
    p.file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| p.display().to_string())
}

pub fn parent_display(p: &Path) -> String {
    p.parent()
        .map(|par| par.display().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_default()
}

pub fn load_from(path: &Path) -> Vec<PathBuf> {
    match std::fs::read(path) {
        Ok(bytes) => parse(&String::from_utf8_lossy(&bytes)),
        Err(_) => Vec::new(),
    }
}

fn save_to(path: &Path, items: &[PathBuf]) -> std::io::Result<()> {
    if items.is_empty() {
        return clear_at(path);
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    crate::buf::atomic_write_bytes(path, render(items).as_bytes()).map_err(std::io::Error::other)
}

pub fn record_at(path: &Path, dir: &Path) -> Vec<PathBuf> {
    let mut items = load_from(path);
    if let Some(norm) = normalize(dir) {
        if items.first() == Some(&norm) {
            return items;
        }
        let k = key(&norm);
        items.retain(|p| key(p) != k);
        items.insert(0, norm);
        items.truncate(MAX_RECENT);
        let _ = save_to(path, &items);
    }
    items
}

pub fn remove_at(path: &Path, dir: &Path) -> Vec<PathBuf> {
    let k = key(dir);
    let mut items = load_from(path);
    let before = items.len();
    items.retain(|p| key(p) != k);
    if items.len() != before {
        let _ = save_to(path, &items);
    }
    items
}

pub fn remove_many_at(path: &Path, dirs: &[PathBuf]) -> Vec<PathBuf> {
    if dirs.is_empty() {
        return load_from(path);
    }
    let rm: std::collections::HashSet<String> = dirs.iter().map(|p| key(p)).collect();
    let mut items = load_from(path);
    let before = items.len();
    items.retain(|p| !rm.contains(&key(p)));
    if items.len() != before {
        let _ = save_to(path, &items);
    }
    items
}

pub fn clear_at(path: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

pub fn load() -> Vec<PathBuf> {
    load_from(&file())
}

pub fn record(dir: &Path) -> Vec<PathBuf> {
    record_at(&file(), dir)
}

pub fn remove(dir: &Path) -> Vec<PathBuf> {
    remove_at(&file(), dir)
}

pub fn remove_many(dirs: &[PathBuf]) -> Vec<PathBuf> {
    remove_many_at(&file(), dirs)
}

pub fn clear() -> std::io::Result<()> {
    clear_at(&file())
}

#[cfg(windows)]
mod jumplist {
    use super::*;
    use std::collections::HashSet;
    use windows::core::{GUID, HSTRING, Interface, PCWSTR};
    use windows::Win32::Foundation::PROPERTYKEY;
    use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
        CoUninitialize,
    };
    use windows::Win32::UI::Controls::INFOTIPSIZE;
    use windows::Win32::UI::Shell::Common::{IObjectArray, IObjectCollection};
    use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
    use windows::Win32::UI::Shell::{
        DestinationList, EnumerableObjectCollection, ICustomDestinationList, IShellLinkW, ShellLink,
    };

    const PKEY_TITLE: PROPERTYKEY = PROPERTYKEY {
        fmtid: GUID::from_u128(0xf29f85e0_4ff9_1068_ab91_08002b27b3d9),
        pid: 2,
    };

    fn filter_user_removed(removed: Vec<PathBuf>, just_opened: Option<&Path>) -> (Vec<PathBuf>, bool) {
        let Some(jo) = just_opened else {
            return (removed, false);
        };
        let jo_key = key(jo);
        let mut reopened = false;
        let persist = removed
            .into_iter()
            .filter(|p| {
                if key(p) == jo_key {
                    reopened = true;
                    false
                } else {
                    true
                }
            })
            .collect();
        (persist, reopened)
    }

    fn exclude_paths(entries: &[PathBuf], removed: &[PathBuf]) -> Vec<PathBuf> {
        if removed.is_empty() {
            return entries.to_vec();
        }
        let rm: HashSet<String> = removed.iter().map(|p| key(p)).collect();
        entries.iter().filter(|p| !rm.contains(&key(p))).cloned().collect()
    }

    fn quote_win_arg(p: &Path) -> String {
        let s = p.to_string_lossy();
        let mut out = String::with_capacity(s.len() + 2);
        out.push('"');
        let mut bs = 0usize;
        for ch in s.chars() {
            match ch {
                '\\' => {
                    bs += 1;
                }
                '"' => {
                    for _ in 0..bs * 2 + 1 {
                        out.push('\\');
                    }
                    out.push('"');
                    bs = 0;
                }
                _ => {
                    for _ in 0..bs {
                        out.push('\\');
                    }
                    out.push(ch);
                    bs = 0;
                }
            }
        }
        for _ in 0..bs * 2 {
            out.push('\\');
        }
        out.push('"');
        out
    }

    struct ComGuard(bool);
    impl ComGuard {
        fn init() -> Self {
            let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
            Self(hr.is_ok())
        }
    }
    impl Drop for ComGuard {
        fn drop(&mut self) {
            if self.0 {
                unsafe { CoUninitialize() };
            }
        }
    }

    unsafe fn write_once(
        list: &ICustomDestinationList,
        exe_h: &HSTRING,
        icon_h: &HSTRING,
        entries: &[PathBuf],
    ) -> Result<Vec<PathBuf>, String> {
        let mut slots: u32 = 0;
        let user_removed: IObjectArray = list.BeginList(&mut slots).map_err(|e| e.to_string())?;
        let res = (|| -> Result<Vec<PathBuf>, String> {
            let count = user_removed.GetCount().unwrap_or(0);
            let mut removed = Vec::with_capacity(count as usize);
            let mut removed_keys = HashSet::with_capacity(count as usize);
            for i in 0..count {
                let Ok(link) = user_removed.GetAt::<IShellLinkW>(i) else { continue };
                let mut buf = [0u16; INFOTIPSIZE as usize];
                if link.GetDescription(&mut buf).is_err() {
                    continue;
                }
                let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
                if len == 0 {
                    continue;
                }
                let p = PathBuf::from(String::from_utf16_lossy(&buf[..len]));
                removed_keys.insert(key(&p));
                removed.push(p);
            }

            let tasks: IObjectCollection =
                CoCreateInstance(&EnumerableObjectCollection, None, CLSCTX_INPROC_SERVER)
                    .map_err(|e| e.to_string())?;
            let cap = (slots as usize).max(1);
            let mut added = 0usize;
            for dir in entries {
                if added >= cap {
                    break;
                }
                if removed_keys.contains(&key(dir)) || !dir.is_dir() {
                    continue;
                }
                let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)
                    .map_err(|e| e.to_string())?;
                link.SetPath(exe_h).map_err(|e| e.to_string())?;
                let args_h = HSTRING::from(quote_win_arg(dir));
                link.SetArguments(&args_h).map_err(|e| e.to_string())?;
                let desc_h = HSTRING::from(dir.as_os_str());
                link.SetDescription(&desc_h).map_err(|e| e.to_string())?;
                link.SetIconLocation(icon_h, 0).map_err(|e| e.to_string())?;
                let store: IPropertyStore = link.cast().map_err(|e| e.to_string())?;
                let title = PROPVARIANT::from(display_name(dir).as_str());
                store.SetValue(&PKEY_TITLE, &title).map_err(|e| e.to_string())?;
                store.Commit().map_err(|e| e.to_string())?;
                tasks.AddObject(&link).map_err(|e| e.to_string())?;
                added += 1;
            }

            if added > 0 {
                let category = HSTRING::from("Recent Folders");
                list.AppendCategory(&category, &tasks).map_err(|e| e.to_string())?;
            }
            list.CommitList().map_err(|e| e.to_string())?;
            Ok(removed)
        })();
        if res.is_err() {
            let _ = list.AbortList();
        }
        res
    }

    pub(super) fn sync_jump_list(entries: &[PathBuf], just_opened: Option<&Path>) -> Result<Vec<PathBuf>, String> {
        let _com = ComGuard::init();
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let exe_h = HSTRING::from(exe.as_os_str());
        let icon_h = HSTRING::from("explorer.exe");

        unsafe {
            let list: ICustomDestinationList =
                CoCreateInstance(&DestinationList, None, CLSCTX_INPROC_SERVER)
                    .map_err(|e| e.to_string())?;
            let removed = write_once(&list, &exe_h, &icon_h, entries)?;
            let (persist_removed, reopened) = filter_user_removed(removed, just_opened);
            if reopened {
                let kept = exclude_paths(entries, &persist_removed);
                let _ = write_once(&list, &exe_h, &icon_h, &kept);
            }
            Ok(persist_removed)
        }
    }

    pub(super) fn clear_jump_list() -> Result<(), String> {
        let _com = ComGuard::init();
        unsafe {
            let list: ICustomDestinationList =
                CoCreateInstance(&DestinationList, None, CLSCTX_INPROC_SERVER)
                    .map_err(|e| e.to_string())?;
            list.DeleteList(PCWSTR::null()).map_err(|e| e.to_string())?;
            Ok(())
        }
    }
}

#[cfg(not(windows))]
mod jumplist {
    use super::*;
    pub(super) fn sync_jump_list(_entries: &[PathBuf], _just_opened: Option<&Path>) -> Result<Vec<PathBuf>, String> {
        Ok(Vec::new())
    }
    pub(super) fn clear_jump_list() -> Result<(), String> {
        Ok(())
    }
}

pub fn sync_jump_list_from_disk(just_opened: Option<&Path>) -> Result<Option<Vec<PathBuf>>, String> {
    let _guard = JL_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let entries = load();
    let removed = jumplist::sync_jump_list(&entries, just_opened)?;
    if removed.is_empty() {
        Ok(None)
    } else {
        Ok(Some(remove_many(&removed)))
    }
}

pub fn clear_jump_list() -> Result<(), String> {
    JL_GEN.fetch_add(1, Ordering::AcqRel);
    let _guard = JL_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    jumplist::clear_jump_list()
}

pub fn clear_jump_list_if_gen(gen: u64) -> Result<(), String> {
    let _guard = JL_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    if JL_GEN.load(Ordering::Acquire) != gen {
        return Ok(());
    }
    jumplist::clear_jump_list()
}

pub(crate) use ui::RecentUi;

mod ui {
    use super::*;
    use std::collections::HashMap;
    use std::path::Path;
    use crate::input::LineInput;
    use crate::theme::{self, Palette, RADIUS};
    use crate::{fileicons, icon_img, Dialog, Pennib};
    use gpui_kit::component::{h_flex, scroll::Scrollbar};
    use gpui_kit::prelude::FluentBuilder as _;
    use gpui_kit::*;

    pub(crate) struct RecentUi {
        pub inp: LineInput,
        pub sel: usize,
        pub scroll: ScrollHandle,
        pub exists: HashMap<String, bool>,
        pub seq: u64,
    }

    impl Pennib {
        pub(crate) fn recent_record(&mut self, dir: &Path, scripted: bool, cx: &mut Context<Self>) {
            if self.purged {
                return;
            }
            self.recent_cleared = false;
            self.recent_folders = record(dir);
            if !scripted {
                self.recent_sync_jumplist(Some(dir.to_path_buf()), cx);
            }
        }

        pub(crate) fn recent_sync_jumplist(&mut self, just_opened: Option<PathBuf>, cx: &mut Context<Self>) {
            if self.scripted || self.purged {
                return;
            }
            let gen = JL_GEN.fetch_add(1, Ordering::AcqRel) + 1;
            cx.spawn(async move |this, cx| {
                let res = cx.background_spawn(async move {
                    sync_jump_list_from_disk(just_opened.as_deref())
                }).await;
                match res {
                    Ok(Some(updated)) => {
                        this.update(cx, |t, cx| {
                            if !t.purged && JL_GEN.load(Ordering::Acquire) == gen {
                                t.recent_folders = updated;
                                let n = t.recent_items().len();
                                if let Some(u) = t.recent_ui.as_mut() {
                                    u.sel = u.sel.min(n.saturating_sub(1));
                                }
                                cx.notify();
                            }
                        }).ok();
                    }
                    Ok(None) => {}
                    Err(_e) => {
                        #[cfg(debug_assertions)]
                        eprintln!("pennib: jump list sync failed: {_e}");
                    }
                }
            }).detach();
        }

        pub(crate) fn recent_refresh(&mut self) -> bool {
            if self.purged {
                return false;
            }
            let next = load();
            if next != self.recent_folders {
                self.recent_folders = next;
                true
            } else {
                false
            }
        }

        pub(crate) fn recent_toggle(&mut self, cx: &mut Context<Self>) {
            if self.recent_ui.is_some() {
                self.recent_ui = None;
                cx.notify();
                return;
            }
            self.tmenu = None;
            self.menu = None;
            self.col_menu = None;
            self.lang_menu = None;
            self.qs = None;
            self.pui.menu = None;
            self.goto = None;
            self.blame_dismiss();
            self.tedit_cancel();
            self.recent_refresh();
            let seq = UI_SEQ.fetch_add(1, Ordering::Relaxed) + 1;
            self.recent_ui = Some(RecentUi {
                inp: LineInput::default(),
                sel: 0,
                scroll: ScrollHandle::new(),
                exists: HashMap::new(),
                seq,
            });
            let paths = self.recent_folders.clone();
            if !paths.is_empty() {
                cx.spawn(async move |this, cx| {
                    let map: HashMap<String, bool> = cx.background_spawn(async move {
                        paths.into_iter().map(|p| (key(&p), p.is_dir())).collect()
                    }).await;
                    this.update(cx, |t, cx| {
                        if let Some(u) = t.recent_ui.as_mut() {
                            if u.seq == seq {
                                u.exists = map;
                                cx.notify();
                            }
                        }
                    }).ok();
                }).detach();
            }
            cx.notify();
        }

        pub(crate) fn recent_items(&self) -> Vec<PathBuf> {
            let Some(ui) = self.recent_ui.as_ref() else {
                return self.recent_folders.clone();
            };
            let q = ui.inp.text.trim().to_lowercase();
            if q.is_empty() {
                return self.recent_folders.clone();
            }
            let mut ranked: Vec<(u32, usize, PathBuf)> = self
                .recent_folders
                .iter()
                .enumerate()
                .filter_map(|(i, p)| {
                    let name = display_name(p);
                    let full = p.to_string_lossy().replace('\\', "/");
                    crate::quick::score(&q, &name, &full).map(|s| (s, i, p.clone()))
                })
                .collect();
            ranked.sort_by_key(|x| (x.0, x.1));
            ranked.into_iter().map(|x| x.2).collect()
        }

        pub(crate) fn recent_open(&mut self, dir: PathBuf, new_window: bool, cx: &mut Context<Self>) {
            self.recent_ui = None;
            if !dir.is_dir() {
                self.recent_remove(&dir, cx);
                self.dialog = Some(Dialog::Msg(
                    "Folder not found".into(),
                    format!("{} no longer exists and was removed from Recent Folders.", dir.display()),
                ));
                cx.notify();
                return;
            }
            if new_window {
                let mut cmd = std::process::Command::new(crate::sys::exe());
                cmd.arg(&dir)
                    .current_dir(&dir)
                    .stdin(std::process::Stdio::null())
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null());
                if let Err(e) = cmd.spawn() {
                    self.dialog = Some(Dialog::Msg(
                        "Open in new window".into(),
                        format!("Could not start a new window: {e}"),
                    ));
                }
                cx.notify();
                return;
            }
            self.open_folder(dir, cx);
        }

        pub(crate) fn recent_remove(&mut self, dir: &Path, cx: &mut Context<Self>) {
            if matches!(&self.target, crate::Target::Folder(cur) if key(cur) == key(dir)) {
                self.recent_cleared = true;
            }
            if self.purged {
                let k = key(dir);
                self.recent_folders.retain(|p| key(p) != k);
            } else {
                self.recent_folders = remove(dir);
                if !self.scripted {
                    self.recent_sync_jumplist(None, cx);
                }
            }
            let n = self.recent_items().len();
            if let Some(u) = self.recent_ui.as_mut() {
                u.sel = u.sel.min(n.saturating_sub(1));
            }
            cx.notify();
        }

        pub(crate) fn recent_clear(&mut self, cx: &mut Context<Self>) {
            self.recent_cleared = true;
            if !self.purged {
                let _ = clear();
            }
            self.recent_folders.clear();
            self.recent_ui = None;
            if !self.scripted && !self.purged {
                let gen = JL_GEN.fetch_add(1, Ordering::AcqRel) + 1;
                cx.spawn(async move |_, cx| {
                    cx.background_spawn(async move {
                        let _ = clear_jump_list_if_gen(gen);
                    }).await;
                }).detach();
            }
            cx.notify();
        }

        pub(crate) fn recent_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) {
            let k = &ev.keystroke;
            let items = self.recent_items();
            let n = items.len();
            match k.key.as_str() {
                "escape" => self.recent_ui = None,
                "r" if crate::cmd(&k.modifiers) && !k.modifiers.shift && !k.modifiers.alt => self.recent_ui = None,
                "p" if crate::cmd(&k.modifiers) && !k.modifiers.shift && !k.modifiers.alt => {
                    self.qs_toggle(cx);
                    return;
                }
                "enter" => {
                    let new_win = crate::cmd(&k.modifiers);
                    let it = self.recent_ui.as_ref().and_then(|u| items.get(u.sel.min(n.saturating_sub(1))).cloned());
                    if let Some(dir) = it {
                        self.recent_open(dir, new_win, cx);
                    }
                }
                "down" | "up" => {
                    if let Some(u) = self.recent_ui.as_mut() {
                        u.sel = if n == 0 {
                            0
                        } else {
                            let cur = u.sel.min(n - 1);
                            if k.key == "down" { (cur + 1) % n } else { (cur + n - 1) % n }
                        };
                        u.scroll.scroll_to_item(u.sel);
                    }
                }
                _ => {
                    if let Some(u) = self.recent_ui.as_mut() {
                        if u.inp.handle(k, cx) == Some(true) {
                            u.sel = 0;
                            u.scroll.scroll_to_item(0);
                        }
                    }
                }
            }
            cx.notify();
        }

        pub(crate) fn recent_popup(&self, p: Palette, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
            let ui = self.recent_ui.as_ref()?;
            let bg: Hsla = if self.mode.is_dark() { hsla(0., 0., 0.17, 1.) } else { hsla(0., 0., 0.98, 1.) };
            let w = 520.0f32.min((self.vp_w - 16.0).max(240.0));
            let left = ((self.vp_w - w) / 2.0).max(8.0);
            let items = self.recent_items();
            let sel = ui.sel.min(items.len().saturating_sub(1));
            let cur_key = self.root.as_ref().map(|r| key(r));
            let row_h = 32.0f32;
            let list_max_h = (row_h * 10.0).min((self.vp_h - 130.0).max(96.0));
            let list = div()
                .id("rc-list")
                .flex()
                .flex_col()
                .max_h(px(list_max_h))
                .overflow_y_scroll()
                .track_scroll(&ui.scroll)
                .children(items.iter().cloned().enumerate().map(|(i, path)| {
                    let name = display_name(&path);
                    let parent = parent_display(&path);
                    let pk = key(&path);
                    let is_open = cur_key.as_deref() == Some(pk.as_str());
                    let exists = ui.exists.get(&pk).copied().unwrap_or(true);
                    let gname = SharedString::from(format!("rcrow{i}"));
                    let (p_open, p_win, p_rm) = (path.clone(), path.clone(), path.clone());
                    h_flex()
                        .id(("rc", i))
                        .group(gname.clone())
                        .h(px(row_h))
                        .flex_none()
                        .px_2()
                        .gap_2()
                        .items_center()
                        .rounded(px(theme::CTRL))
                        .cursor_pointer()
                        .when(i == sel, |d| d.bg(p.selection.opacity(0.6)))
                        .when(i != sel, |d| d.hover(|d| d.bg(p.hover)))
                        .tooltip(crate::tip(if !exists {
                            format!("{} (folder no longer exists) - click to remove", path.display())
                        } else if is_open {
                            format!("{} - currently open; Ctrl+click for new window", path.display())
                        } else {
                            format!("{} - click to open, Ctrl+click for new window", path.display())
                        }))
                        .on_click(cx.listener(move |this, ev: &ClickEvent, _, cx| {
                            let new_win = crate::cmd(&ev.modifiers());
                            this.recent_open(p_open.clone(), new_win, cx);
                        }))
                        .child(icon_img(fileicons::icon_id(&name, true, false)).w(px(15.)).h(px(15.)))
                        .child(
                            div()
                                .flex_none()
                                .max_w(px(220.))
                                .truncate()
                                .text_color(if exists { p.fg } else { p.fg_dim })
                                .child(name),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_xs()
                                .text_color(p.fg_dim)
                                .child(parent),
                        )
                        .when(is_open, |d| {
                            d.child(
                                div()
                                    .id(("rco", i))
                                    .flex_none()
                                    .text_xs()
                                    .text_color(p.fg_dim)
                                    .tooltip(crate::tip("This folder is open in the current window"))
                                    .child("open"),
                            )
                        })
                        .when(!exists, |d| {
                            d.child(
                                div()
                                    .id(("rcm", i))
                                    .flex_none()
                                    .text_xs()
                                    .text_color(p.error)
                                    .tooltip(crate::tip("This folder could not be found on disk"))
                                    .child("(missing)"),
                            )
                        })
                        .child(
                            h_flex()
                                .gap(px(2.))
                                .flex_none()
                                .invisible()
                                .group_hover(gname, |d| d.visible())
                                .when(exists, |d| {
                                    d.child(
                                        div()
                                            .id(("rc-nw", i))
                                            .w(px(22.))
                                            .h(px(22.))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .rounded(px(4.))
                                            .hover(|d| d.bg(p.border))
                                            .tooltip(crate::tip("Open this folder in a new window"))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.recent_open(p_win.clone(), true, cx);
                                                cx.stop_propagation();
                                            }))
                                            .child(svg().path("pennib/new-window.svg").w(px(13.)).h(px(13.)).text_color(p.fg)),
                                    )
                                })
                                .child(
                                    div()
                                        .id(("rc-rm", i))
                                        .w(px(22.))
                                        .h(px(22.))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded(px(4.))
                                        .hover(|d| d.bg(p.border))
                                        .tooltip(crate::tip("Remove this folder from Recent Folders"))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.recent_remove(&p_rm, cx);
                                            cx.stop_propagation();
                                        }))
                                        .child(svg().path("icons/close.svg").w(px(13.)).h(px(13.)).text_color(p.fg_dim)),
                                ),
                        )
                }));
            let hint = if self.recent_folders.is_empty() {
                "No recent folders yet"
            } else if items.is_empty() {
                "No matches"
            } else {
                "Enter: open · Ctrl+Enter: new window"
            };
            let has_any = !self.recent_folders.is_empty();
            Some(
                div()
                    .id("recent-popup")
                    .absolute()
                    .top(px(40.))
                    .left(px(left))
                    .occlude()
                    .w(px(w))
                    .p_1()
                    .gap_1()
                    .rounded(px(RADIUS))
                    .bg(bg)
                    .shadow_lg()
                    .border_1()
                    .border_color(p.border)
                    .text_sm()
                    .text_color(p.fg)
                    .flex()
                    .flex_col()
                    .on_mouse_down(MouseButton::Left, cx.listener(|_, _, _, cx| cx.stop_propagation()))
                    .child(crate::input_box(&ui.inp, true, p, "Open recent folder…"))
                    .child(
                        div()
                            .relative()
                            .child(list)
                            .when(!items.is_empty(), |d| d.child(Scrollbar::vertical(&ui.scroll))),
                    )
                    .child(
                        h_flex()
                            .px_2()
                            .h(px(24.))
                            .items_center()
                            .justify_between()
                            .border_t_1()
                            .border_color(p.border)
                            .child(div().text_xs().text_color(p.fg_dim).child(crate::keys(hint)))
                            .when(has_any, |d| {
                                d.child(
                                    div()
                                        .id("rc-clear")
                                        .px_2()
                                        .h(px(20.))
                                        .flex()
                                        .items_center()
                                        .rounded(px(4.))
                                        .cursor_pointer()
                                        .text_xs()
                                        .text_color(p.fg_dim)
                                        .hover(|d| d.bg(p.hover).text_color(p.fg))
                                        .tooltip(crate::tip("Clear the list of recent folders and the taskbar jump list"))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.recent_clear(cx);
                                            cx.stop_propagation();
                                        }))
                                        .child("Clear Recently Opened"),
                                )
                            }),
                    ),
            )
        }

        pub(crate) fn recent_empty_sidebar(&self, p: Palette, cx: &mut Context<Self>) -> Option<Div> {
            if self.recent_folders.is_empty() {
                return None;
            }
            let header = h_flex()
                .items_center()
                .justify_between()
                .flex_none()
                .child(div().text_xs().text_color(p.fg_dim).child("RECENT FOLDERS"))
                .child(
                    div()
                        .id("es-rc-clear")
                        .px_1()
                        .h(px(20.))
                        .flex()
                        .items_center()
                        .rounded(px(4.))
                        .cursor_pointer()
                        .text_xs()
                        .text_color(p.fg_dim)
                        .hover(|d| d.bg(p.hover).text_color(p.fg))
                        .tooltip(crate::tip("Clear the list of recent folders and the taskbar jump list"))
                        .on_click(cx.listener(|this, _, _, cx| this.recent_clear(cx)))
                        .child("Clear"),
                );
            let rows = self.recent_folders.iter().take(EMPTY_SIDEBAR_MAX).cloned().enumerate().map(|(i, path)| {
                let name = display_name(&path);
                let gname = SharedString::from(format!("esrc{i}"));
                let (p_open, p_rm) = (path.clone(), path.clone());
                h_flex()
                    .id(("es-rc", i))
                    .group(gname.clone())
                    .h(px(26.))
                    .flex_none()
                    .px_1()
                    .gap_2()
                    .items_center()
                    .rounded(px(theme::CTRL))
                    .cursor_pointer()
                    .hover(|d| d.bg(p.hover))
                    .active(|d| d.bg(p.border))
                    .tooltip(crate::tip(format!("{} - click to open, Ctrl+click for new window", path.display())))
                    .on_click(cx.listener(move |this, ev: &ClickEvent, _, cx| {
                        let new_win = crate::cmd(&ev.modifiers());
                        this.recent_open(p_open.clone(), new_win, cx);
                    }))
                    .child(icon_img(fileicons::icon_id(&name, true, false)).w(px(14.)).h(px(14.)))
                    .child(div().flex_1().min_w_0().truncate().text_sm().text_color(p.fg).child(name))
                    .child(
                        div()
                            .id(("es-rc-rm", i))
                            .w(px(20.))
                            .h(px(20.))
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(4.))
                            .invisible()
                            .group_hover(gname, |d| d.visible())
                            .hover(|d| d.bg(p.border))
                            .tooltip(crate::tip("Remove this folder from Recent Folders"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.recent_remove(&p_rm, cx);
                                cx.stop_propagation();
                            }))
                            .child(svg().path("icons/close.svg").w(px(12.)).h(px(12.)).text_color(p.fg_dim)),
                    )
            });
            Some(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .pt_2()
                    .gap_1()
                    .border_t_1()
                    .border_color(p.border)
                    .child(header)
                    .child(
                        div()
                            .relative()
                            .flex_1()
                            .min_h_0()
                            .child(
                                div()
                                    .id("es-rc-list")
                                    .flex()
                                    .flex_col()
                                    .size_full()
                                    .overflow_y_scroll()
                                    .track_scroll(&self.recent_es_scroll)
                                    .gap_0p5()
                                    .children(rows),
                            )
                            .child(Scrollbar::vertical(&self.recent_es_scroll)),
                    ),
            )
        }
    }
}

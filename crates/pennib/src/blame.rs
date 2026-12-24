//! GitLens-like blame: `git blame --porcelain` parsed into an interned commit table, inline line
//! annotation, optional gutter column and a hover card. Git runs only off the UI thread, only in trusted repos.
use super::*;
use std::{collections::{BTreeSet, HashMap}, path::Path, time::Duration};

use crate::patch::git_bytes_limited;

pub const MAX_BYTES: u64 = 2 * 1024 * 1024;
pub const MAX_LINES: usize = 50_000;
/// Minimum gap between the starts of two edit-driven blame runs of one tab.
pub const MIN_GAP: Duration = Duration::from_secs(4);
const RUN_TIMEOUT: Duration = Duration::from_secs(60);
const MAX_OUT: usize = 64 << 20;

pub fn too_big(size: u64, lines: usize) -> bool { size > MAX_BYTES || lines > MAX_LINES }

/// Debounce `ms` stretched so that runs start at least `MIN_GAP` apart (`since` = time since the last start).
pub fn throttle_ms(ms: u64, since: Option<Duration>) -> u64 {
    match since { Some(d) if d < MIN_GAP => ms.max((MIN_GAP - d).as_millis() as u64), _ => ms }
}
pub const GUTTER_W: f32 = 244.0;
const CARD_W: f32 = 384.0;
const MAX_REF_PILLS: usize = 6;
const MAX_DETAIL_CACHE: usize = 128;
const DETAIL_TIMEOUT: Duration = Duration::from_secs(10);
const REF_TIMEOUT: Duration = Duration::from_secs(5);
const DETAIL_MAX_OUT: usize = 8 << 20;
const REF_MAX_OUT: usize = 256 * 1024;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Commit {
    pub hash: String,
    pub author: String,
    pub email: String,
    pub time: i64,
    pub summary: String,
    /// Path of the file at that commit (differs from the current one after a rename).
    pub file: String,
    pub uncommitted: bool,
    pub boundary: bool,
    /// 0..1, newer = higher (colours the age bar).
    pub age: f32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CommitStat { pub files: usize, pub insertions: u64, pub deletions: u64 }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RefKind { CurrentBranch, LocalBranch, RemoteBranch, Tag }

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitRef { pub name: String, pub kind: RefKind }

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CommitDetails {
    pub message: String,
    pub email: String,
    pub parents: usize,
    pub stat: Option<CommitStat>,
    pub refs: Vec<CommitRef>,
}

impl Commit {
    pub fn short(&self) -> &str { &self.hash[..self.hash.len().min(7)] }
}

/// Per-line commit index into the interned table (one entry per commit, not per line).
#[derive(Default, Debug)]
pub struct Data { pub commits: Vec<Commit>, pub lines: Vec<u32> }

impl Data {
    pub fn at(&self, line: usize) -> Option<&Commit> {
        self.lines.get(line).and_then(|&c| self.commits.get(c as usize))
    }
    /// First line of a run of the same commit (label shown only there).
    pub fn first(&self, line: usize) -> bool { line == 0 || self.lines.get(line - 1) != self.lines.get(line) }
}

fn parse_header(l: &[u8]) -> Option<(&str, usize)> {
    if l.len() < 42 || l[40] != b' ' || !l[..40].iter().all(|b| b.is_ascii_hexdigit()) { return None; }
    let h = std::str::from_utf8(&l[..40]).ok()?;
    let mut it = std::str::from_utf8(&l[41..]).ok()?.split(' ');
    let _orig = it.next()?;
    let fin: usize = it.next()?.parse().ok()?;
    Some((h, fin))
}

/// Parses `git blame --porcelain` output. Metadata only follows the first line of each commit; later lines of
/// the same commit have just the header and the tab-prefixed content, so commits are interned by hash.
pub fn parse(out: &[u8]) -> Data {
    let mut d = Data::default();
    let mut ix: HashMap<String, u32> = HashMap::new();
    let (mut cur, mut pending): (usize, Option<(u32, usize)>) = (0, None);
    for l in out.split(|&b| b == b'\n') {
        if l.first() == Some(&b'\t') {
            if let Some((c, fl)) = pending.take() {
                if fl >= 1 { if d.lines.len() < fl { d.lines.resize(fl, u32::MAX); } d.lines[fl - 1] = c; }
            }
            continue;
        }
        if let Some((h, fl)) = parse_header(l) {
            let c = match ix.get(h) {
                Some(&c) => c,
                None => {
                    let c = d.commits.len() as u32;
                    let unc = h.bytes().all(|b| b == b'0');
                    d.commits.push(Commit { hash: h.to_string(), uncommitted: unc, author: if unc { "You".into() } else { String::new() }, summary: if unc { "Not committed yet".into() } else { String::new() }, ..Default::default() });
                    ix.insert(h.to_string(), c);
                    c
                }
            };
            cur = c as usize;
            pending = Some((c, fl));
            continue;
        }
        let Some(c) = d.commits.get_mut(cur) else { continue };
        let (k, v) = match l.iter().position(|&b| b == b' ') { Some(i) => (&l[..i], &l[i + 1..]), None => (l, &b""[..]) };
        if c.uncommitted { continue; }
        match k {
            b"author" => c.author = String::from_utf8_lossy(v).into_owned(),
            b"author-mail" => {
                let m = String::from_utf8_lossy(v);
                c.email = m.trim().trim_start_matches('<').trim_end_matches('>').to_string();
            }
            b"author-time" => c.time = std::str::from_utf8(v).ok().and_then(|s| s.parse().ok()).unwrap_or(0),
            b"summary" => c.summary = String::from_utf8_lossy(v).into_owned(),
            b"filename" => c.file = String::from_utf8_lossy(v).into_owned(),
            b"boundary" => c.boundary = true,
            _ => {}
        }
    }
    let (mut lo, mut hi) = (i64::MAX, i64::MIN);
    for c in d.commits.iter().filter(|c| !c.uncommitted) { lo = lo.min(c.time); hi = hi.max(c.time); }
    for c in d.commits.iter_mut() {
        c.age = if c.uncommitted || hi <= lo { 1.0 } else { c.time.saturating_sub(lo) as f32 / hi.saturating_sub(lo) as f32 };
    }
    d
}

/// `git blame` for `rel` (repo-relative, `/` separators). With `contents` the buffer is passed on stdin
/// (`--contents -`) so unsaved and new lines come back as uncommitted.
pub fn run(repo: &Path, rel: &str, contents: Option<&[u8]>) -> Result<Data, String> {
    let mut args = vec!["blame", "--porcelain"];
    if contents.is_some() { args.extend(["--contents", "-"]); }
    args.extend(["--", rel]);
    git_bytes_limited(repo, &args, contents, RUN_TIMEOUT, MAX_OUT).map(|o| parse(&o))
}

pub fn parse_refs(decor: &str, contains: Option<&str>) -> Vec<CommitRef> {
    let mut current: Option<String> = None;
    let mut tags = BTreeSet::new();
    let mut locals = BTreeSet::new();
    let mut remotes = BTreeSet::new();

    for raw in decor.split(", ") {
        let item = raw.trim();
        if item.is_empty() || item == "HEAD" { continue; }
        if let Some(n) = item.strip_prefix("HEAD -> refs/heads/") {
            if !n.is_empty() { current = Some(n.to_string()); }
        } else if let Some(n) = item.strip_prefix("tag: refs/tags/") {
            if !n.is_empty() { tags.insert(n.to_string()); }
        } else if let Some(n) = item.strip_prefix("refs/heads/") {
            if !n.is_empty() { locals.insert(n.to_string()); }
        } else if let Some(n) = item.strip_prefix("refs/remotes/") {
            if !n.is_empty() && n.contains('/') && !n.ends_with("/HEAD") {
                remotes.insert(n.to_string());
            }
        }
    }

    if let Some(text) = contains {
        for line in text.lines() {
            let line = line.trim_end_matches('\r');
            let Some((mark, refname)) = line.split_once('\t') else { continue };
            if let Some(n) = refname.strip_prefix("refs/heads/") {
                if n.is_empty() { continue; }
                if mark == "*" { current = Some(n.to_string()); } else { locals.insert(n.to_string()); }
            } else if let Some(n) = refname.strip_prefix("refs/remotes/") {
                if !n.is_empty() && n.contains('/') && !n.ends_with("/HEAD") {
                    remotes.insert(n.to_string());
                }
            }
        }
    }

    if let Some(cur) = current.as_deref() {
        locals.remove(cur);
    }

    let mut out = Vec::new();
    if let Some(cur) = current.as_ref() {
        out.push(CommitRef { name: cur.clone(), kind: RefKind::CurrentBranch });
    }
    for t in tags {
        out.push(CommitRef { name: t, kind: RefKind::Tag });
    }
    for l in &locals {
        out.push(CommitRef { name: l.clone(), kind: RefKind::LocalBranch });
    }
    for r in remotes {
        let short = r.split_once('/').map(|(_, b)| b).unwrap_or(r.as_str());
        if current.as_deref() == Some(short) || locals.contains(short) {
            continue;
        }
        out.push(CommitRef { name: r, kind: RefKind::RemoteBranch });
    }
    out
}

pub fn parse_details(show_out: &[u8], has_numstat: bool, contains_out: Option<&[u8]>) -> Option<CommitDetails> {
    let mut parts = show_out.split(|&b| b == 0);
    let t_parents = parts.next()?;
    let t_email = parts.next()?;
    let t_decor = parts.next()?;
    let t_msg = parts.next()?;

    let parents = String::from_utf8_lossy(t_parents).split_whitespace().count();
    let email = String::from_utf8_lossy(t_email).trim().to_string();
    let decor = String::from_utf8_lossy(t_decor);
    let message = String::from_utf8_lossy(t_msg).trim().to_string();

    let stat = if has_numstat {
        let mut s = CommitStat::default();
        for tok in parts {
            let mut start = 0;
            while start < tok.len() && matches!(tok[start], b'\n' | b'\r') {
                start += 1;
            }
            let tok = &tok[start..];
            if tok.is_empty() { continue; }
            let Some(i1) = tok.iter().position(|&b| b == b'\t') else { continue };
            let rest = &tok[i1 + 1..];
            let Some(rel_i2) = rest.iter().position(|&b| b == b'\t') else { continue };
            let i2 = i1 + 1 + rel_i2;
            if i2 + 1 >= tok.len() { continue; }
            let a = &tok[..i1];
            let d = &tok[i1 + 1..i2];
            if a == b"-" && d == b"-" {
                s.files += 1;
            } else if let (Ok(ins), Ok(del)) = (
                std::str::from_utf8(a).ok().unwrap_or("").parse::<u64>(),
                std::str::from_utf8(d).ok().unwrap_or("").parse::<u64>(),
            ) {
                s.files += 1;
                s.insertions = s.insertions.saturating_add(ins);
                s.deletions = s.deletions.saturating_add(del);
            }
        }
        Some(s)
    } else {
        None
    };

    let contains_str = contains_out.map(|b| String::from_utf8_lossy(b));
    let refs = parse_refs(&decor, contains_str.as_deref());
    Some(CommitDetails { message, email, parents, stat, refs })
}

pub fn details(repo: &Path, hash: &str) -> Option<CommitDetails> {
    if !is_hash(hash) { return None; }
    let (show_res, contains_res) = std::thread::scope(|sc| {
        let h_refs = sc.spawn(|| {
            git_bytes_limited(
                repo,
                &["for-each-ref", "--contains", hash, "--format=%(HEAD)\t%(refname)", "--", "refs/heads", "refs/remotes"],
                None,
                REF_TIMEOUT,
                REF_MAX_OUT,
            ).ok()
        });
        let show = match git_bytes_limited(
            repo,
            &[
                "show", "-m", "--first-parent", "--no-renames", "--no-color",
                "--no-ext-diff", "--no-textconv", "--no-notes", "--decorate=full",
                "--numstat", "-z", "--format=tformat:%P%x00%ae%x00%D%x00%B%x00", hash,
            ],
            None,
            DETAIL_TIMEOUT,
            DETAIL_MAX_OUT,
        ) {
            Ok(out) => Some((out, true)),
            Err(_) => git_bytes_limited(
                repo,
                &[
                    "show", "-s", "--no-color", "--no-notes", "--decorate=full",
                    "--format=tformat:%P%x00%ae%x00%D%x00%B", hash,
                ],
                None,
                DETAIL_TIMEOUT,
                1 << 20,
            ).ok().map(|out| (out, false)),
        };
        (show, h_refs.join().ok().flatten())
    });
    let (show_bytes, has_numstat) = show_res?;
    parse_details(&show_bytes, has_numstat, contains_res.as_deref())
}

fn skip_msg() -> String { format!("Blame skipped: file over {} MB / {}k lines", MAX_BYTES >> 20, MAX_LINES / 1000) }

pub fn is_hash(h: &str) -> bool { (7..=64).contains(&h.len()) && h.bytes().all(|b| b.is_ascii_hexdigit()) }

pub fn rel_time(now: i64, t: i64) -> String {
    let s = now.saturating_sub(t).max(0);
    let n = |v: i64, u: &str| format!("{v} {u}{} ago", if v == 1 { "" } else { "s" });
    if s < 45 { "just now".into() }
    else if s < 3600 { n((s / 60).max(1), "minute") }
    else if s < 86_400 { n(s / 3600, "hour") }
    else if s < 7 * 86_400 { n(s / 86_400, "day") }
    else if s < 30 * 86_400 { n(s / (7 * 86_400), "week") }
    else if s < 365 * 86_400 { n(s / (30 * 86_400), "month") }
    else { n(s / (365 * 86_400), "year") }
}

pub fn abs_time(t: i64) -> String {
    match chrono::DateTime::from_timestamp(t, 0) {
        Some(d) => d.with_timezone(&chrono::Local).format("%b %d, %Y, %H:%M").to_string(),
        None => String::new(),
    }
}

pub fn now() -> i64 { chrono::Utc::now().timestamp() }

pub fn inline_text(c: &Commit, now: i64) -> String {
    if c.uncommitted { return "Not committed yet".into(); }
    format!("{}, {} \u{2022} {}", c.author, rel_time(now, c.time), c.summary)
}

fn avatar_color(name: &str) -> Hsla {
    let h = name.bytes().fold(7u32, |a, b| a.wrapping_mul(31).wrapping_add(b as u32));
    hsla((h % 360) as f32 / 360.0, 0.45, 0.42, 1.0)
}

fn initial(name: &str) -> String { name.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().to_string()).unwrap_or_else(|| "?".into()) }

/// Per-tab cache; `data` stays until a newer result arrives.
#[derive(Default)]
pub struct BlameState {
    pub data: Option<Arc<Data>>,
    /// A git job is running (waiting out the debounce or in git); further touches only mark `again`.
    pub running: bool,
    pub again: bool,
    pub skip: Option<String>,
    /// Bumped by every touch; a job's result is applied only if it still matches (otherwise it is stale).
    pub gen: u64,
    pub last_start: Option<std::time::Instant>,
}

impl BlameState {
    /// A touch arrived: invalidate in-flight results. Returns true if a job must be started now.
    pub fn touch(&mut self) -> bool {
        self.gen = self.gen.wrapping_add(1);
        if self.running { self.again = true; false } else { self.running = true; true }
    }
    /// Job snapshot taken: it covers everything touched so far.
    pub fn snapshot(&mut self) -> u64 { self.again = false; self.last_start = Some(std::time::Instant::now()); self.gen }
    /// Job done. Returns (apply result, rerun needed).
    pub fn finish(&mut self, job_gen: u64) -> (bool, bool) {
        self.running = false;
        (job_gen == self.gen, std::mem::take(&mut self.again))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum HoverTarget { Editor(usize), History(usize) }

#[derive(Clone, Copy, PartialEq)]
pub enum CardAnchor {
    Editor { line: usize, x: f32, y: f32 },
    History { index: usize, y: f32 },
}

pub struct Card { pub anchor: CardAnchor, pub commit: Commit, pub copied: bool }

/// Bits of the row renderer, kept here so main.rs stays small.
pub fn gutter_cell(i: usize, c: &Commit, first: bool, now: i64, p: &Palette, weak: &WeakEntity<Pennib>) -> Stateful<Div> {
    let bar = if c.uncommitted { p.warn } else { p.accent.opacity(0.18 + 0.82 * c.age) };
    let (w1, w2, w3) = (weak.clone(), weak.clone(), weak.clone());
    let (hash, file) = (c.hash.clone(), c.file.clone());
    let mut d = div().id(("bg", i)).w(px(GUTTER_W)).h_full().flex_none().flex().items_center().font_family(theme::ui_font()).text_size(px(11.5)).cursor_pointer()
        .child(div().w(px(3.)).h_full().flex_none().bg(bar))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_mouse_move(move |ev: &MouseMoveEvent, _, cx| { let pos = ev.position; w1.update(cx, |n, cx| n.blame_hover(i, pos, cx)).ok(); })
        .on_hover(move |on: &bool, _, cx| { if !*on { w2.update(cx, |n, cx| n.blame_leave(HoverTarget::Editor(i), cx)).ok(); } })
        .on_click(move |_, _, cx| { let (h, f) = (hash.clone(), file.clone()); w3.update(cx, |n, cx| n.show_commit(&h, &f, cx)).ok(); });
    if first {
        d = d.child(div().w(px(96.)).flex_none().pl(px(6.)).truncate().text_color(p.fg).child(if c.uncommitted { "You".to_string() } else { c.author.clone() }))
            .child(div().w(px(84.)).flex_none().pl(px(4.)).truncate().text_color(p.fg_dim).child(if c.uncommitted { "Uncommitted".to_string() } else { rel_time(now, c.time) }))
            .child(div().flex_none().pl(px(4.)).font_family(theme::mono_font()).text_color(p.fg_dim.opacity(0.8)).child(if c.uncommitted { String::new() } else { c.short().to_string() }));
    }
    d
}

pub fn inline_label(i: usize, text: String, left: f32, p: &Palette, weak: &WeakEntity<Pennib>) -> Stateful<Div> {
    let (w1, w2) = (weak.clone(), weak.clone());
    div().id(("bi", i)).absolute().top_0().h_full().left(px(left)).flex().items_center().px(px(4.)).whitespace_nowrap().italic().text_size(px(12.))
        .text_color(p.fg_dim.opacity(0.75)).child(text)
        .on_mouse_move(move |ev: &MouseMoveEvent, _, cx| { let pos = ev.position; w1.update(cx, |n, cx| n.blame_hover(i, pos, cx)).ok(); })
        .on_hover(move |on: &bool, _, cx| { if !*on { w2.update(cx, |n, cx| n.blame_leave(HoverTarget::Editor(i), cx)).ok(); } })
}

impl Pennib {
    pub fn blame_on(&self) -> bool { self.blame_inline || self.blame_gutter }

    /// Width reserved left of the line numbers.
    pub fn blame_w(&self) -> f32 { self.blame_w_for(self.active) }
    pub fn blame_w_for(&self, ti: usize) -> f32 {
        if self.blame_gutter && self.tabs.get(ti).is_some_and(|t| t.blame.data.is_some()) { GUTTER_W } else { 0.0 }
    }

    /// (Re)compute blame for the active tab in the background after `ms` (debounce; later calls supersede earlier ones).
    pub fn blame_touch(&mut self, ms: u64, edit: bool, cx: &mut Context<Self>) {
        if !self.blame_on() || self.git_trust != Some(true) { return; }
        let Some(repo) = self.git_root.clone() else { return };
        let Some(t) = self.tabs.get_mut(self.active) else { return };
        if t.diff.is_some() { return; }
        let Ok(rel) = t.path.strip_prefix(&repo).map(|r| r.to_string_lossy().replace('\\', "/")) else { t.blame.data = None; return };
        let (size, lines) = match &t.buf { Buf::Map(d) => (d.size, if d.ready() { d.line_count() } else { 0 }), Buf::Edit(e) => (e.rope.len_bytes() as u64, e.rope.len_lines()), Buf::Err(_) => return };
        if let Buf::Edit(e) = &t.buf { if matches!(e.enc, buf::Enc::Utf16Le | buf::Enc::Utf16Be) { t.blame.data = None; t.blame.skip = Some("Blame: UTF-16 not supported".into()); return; } }
        if too_big(size, lines) { t.blame.data = None; t.blame.skip = Some(skip_msg()); return; }
        t.blame.skip = None;
        let delay = if edit { throttle_ms(ms, t.blame.last_start.map(|l| l.elapsed())) } else { ms };
        if !t.blame.touch() { return; }
        let tid = t.id;
        cx.spawn(async move |this, cx| {
            if delay > 0 { cx.background_executor().timer(Duration::from_millis(delay)).await; }
            // Snapshot the buffer after the debounce; re-check the size limits now (a paste may have grown it).
            let snap = this.update(cx, |n, _| {
                let t = n.tabs.iter_mut().find(|t| t.id == tid && t.diff.is_none())?;
                let (size, lines) = match &t.buf { Buf::Map(d) => (d.size, if d.ready() { d.line_count() } else { 0 }), Buf::Edit(e) => (e.rope.len_bytes() as u64, e.rope.len_lines()), Buf::Err(_) => (0, 0) };
                if too_big(size, lines) { t.blame.running = false; t.blame.data = None; t.blame.skip = Some(skip_msg()); return Some(None); }
                let g = t.blame.snapshot();
                Some(Some((g, match &t.buf { Buf::Edit(e) if e.dirty() => Some((e.rope.clone(), e.crlf, e.enc == buf::Enc::Utf8Bom)), _ => None })))
            }).ok().flatten();
            let Some(Some((job_gen, snap))) = snap else {
                this.update(cx, |n, cx| { if let Some(t) = n.tabs.iter_mut().find(|t| t.id == tid) { if t.blame.skip.is_none() { t.blame.running = false; } } cx.notify(); }).ok();
                return;
            };
            let t0 = std::time::Instant::now();
            let r = cx.background_spawn(async move {
                let bytes = snap.map(|(rope, crlf, bom)| {
                    let mut v: Vec<u8> = if bom { vec![0xEF, 0xBB, 0xBF] } else { vec![] };
                    for ch in rope.chunks() { if crlf && ch.contains('\n') { v.extend_from_slice(ch.replace('\n', "\r\n").as_bytes()); } else { v.extend_from_slice(ch.as_bytes()); } }
                    v
                });
                run(&repo, &rel, bytes.as_deref())
            }).await;
            if std::env::var_os("PENNIB_BLAME_LOG").is_some() { eprintln!("blame {} ms: {:?}", t0.elapsed().as_millis(), r.as_ref().map(|d| d.lines.len())); }
            this.update(cx, |n, cx| {
                let active_id = n.tabs.get(n.active).map(|a| a.id);
                if let Some(t) = n.tabs.iter_mut().find(|t| t.id == tid && t.diff.is_none()) {
                    let (apply, again) = t.blame.finish(job_gen);
                    if apply { match r { Ok(d) => t.blame.data = Some(Arc::new(d)), Err(_) => t.blame.data = None } }
                    if again && active_id == Some(tid) { n.blame_touch(50, true, cx); }
                }
                cx.notify();
            }).ok();
        }).detach();
    }

    pub fn blame_hover(&mut self, line: usize, pos: Point<Pixels>, cx: &mut Context<Self>) {
        self.bclose_seq += 1;
        if matches!(self.bcard.as_ref().map(|c| c.anchor), Some(CardAnchor::Editor { line: cur, .. }) if cur == line) { return; }
        if self.bhover.is_some_and(|(t, _)| t == HoverTarget::Editor(line)) { self.bpos = pos; return; }
        self.bseq += 1;
        let seq = self.bseq;
        self.bhover = Some((HoverTarget::Editor(line), seq));
        self.bpos = pos;
        let delay = if matches!(self.bcard.as_ref().map(|c| c.anchor), Some(CardAnchor::Editor { .. })) { 120 } else { 300 };
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(delay)).await;
            this.update(cx, |n, cx| {
                if n.bhover == Some((HoverTarget::Editor(line), seq)) {
                    let b = n.tb();
                    let (x, y) = (f32::from(n.bpos.x - b.origin.x), f32::from(n.bpos.y - b.origin.y));
                    n.blame_open_card(line, x, y, cx);
                }
            }).ok();
        }).detach();
    }

    pub fn gv_commit_hover(&mut self, index: usize, pos: Point<Pixels>, cx: &mut Context<Self>) {
        self.bclose_seq += 1;
        if self.tmenu.is_some() || self.menu.is_some() || self.qs.is_some() || self.recent_ui.is_some() { return; }
        if matches!(self.bcard.as_ref().map(|c| c.anchor), Some(CardAnchor::History { index: cur, .. }) if cur == index) { return; }
        if self.bhover.is_some_and(|(t, _)| t == HoverTarget::History(index)) { self.bpos = pos; return; }
        self.bseq += 1;
        let seq = self.bseq;
        self.bhover = Some((HoverTarget::History(index), seq));
        self.bpos = pos;
        let delay = if matches!(self.bcard.as_ref().map(|c| c.anchor), Some(CardAnchor::History { .. })) { 120 } else { 240 };
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(delay)).await;
            this.update(cx, |n, cx| {
                if n.bhover == Some((HoverTarget::History(index), seq))
                    && n.side_changes
                    && n.tmenu.is_none()
                    && n.menu.is_none()
                    && n.qs.is_none()
                    && n.recent_ui.is_none()
                {
                    let y = f32::from(n.bpos.y);
                    n.gv_open_commit_card(index, y, cx);
                }
            }).ok();
        }).detach();
    }

    pub fn blame_leave(&mut self, target: HoverTarget, cx: &mut Context<Self>) {
        if self.bhover.is_some_and(|(t, _)| t == target) {
            self.bhover = None;
        }
        if self.bhover.is_none() {
            self.blame_close_later(cx);
        }
    }

    fn blame_close_later(&mut self, cx: &mut Context<Self>) {
        if self.bcard.is_none() { return; }
        self.bclose_seq += 1;
        let seq = self.bclose_seq;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(260)).await;
            this.update(cx, |n, cx| { if n.bclose_seq == seq && !n.bcard_hover && n.bhover.is_none() { n.bcard = None; cx.notify(); } }).ok();
        }).detach();
    }

    pub fn blame_dismiss(&mut self) { self.bcard = None; self.bhover = None; self.bcard_hover = false; }

    fn fetch_commit_details(&mut self, hash: &str, cx: &mut Context<Self>) {
        if self.git_trust != Some(true) || self.bdetails.contains_key(hash) { return; }
        let Some(repo) = self.git_root.clone() else { return };
        if !self.bdetail_loading.insert(hash.to_string()) { return; }
        let h = hash.to_string();
        let gen = self.bdetail_gen;
        cx.spawn(async move |this, cx| {
            let h2 = h.clone();
            let d = cx.background_spawn(async move { details(&repo, &h2) }).await;
            this.update(cx, |n, cx| {
                if n.bdetail_gen != gen { return; }
                n.bdetail_loading.remove(&h);
                if let Some(d) = d {
                    if n.bdetails.len() >= MAX_DETAIL_CACHE { n.bdetails.clear(); }
                    n.bdetails.insert(h, d);
                }
                cx.notify();
            }).ok();
        }).detach();
    }

    pub fn blame_open_card(&mut self, line: usize, x: f32, y: f32, cx: &mut Context<Self>) {
        let Some(t) = self.tab() else { return };
        let Some(c) = t.blame.data.as_ref().and_then(|d| d.at(line)).cloned() else { return };
        if !c.uncommitted {
            self.fetch_commit_details(&c.hash, cx);
        }
        self.bcard = Some(Card { anchor: CardAnchor::Editor { line, x, y }, commit: c, copied: false });
        cx.notify();
    }

    pub fn gv_open_commit_card(&mut self, index: usize, y: f32, cx: &mut Context<Self>) {
        let Some(gc) = self.gv.commits.get(index).cloned() else { return };
        let c = Commit {
            hash: gc.hash,
            author: gc.author,
            time: gc.time,
            summary: gc.subject,
            ..Default::default()
        };
        self.fetch_commit_details(&c.hash, cx);
        self.bcard = Some(Card { anchor: CardAnchor::History { index, y }, commit: c, copied: false });
        cx.notify();
    }

    pub fn copy_hash(&mut self, cx: &mut Context<Self>) {
        if let Some(c) = self.bcard.as_mut() { cx.write_to_clipboard(ClipboardItem::new_string(c.commit.hash.clone())); c.copied = true; }
        cx.notify();
    }

    pub fn show_commit(&mut self, hash: &str, file: &str, cx: &mut Context<Self>) {
        if hash.bytes().all(|b| b == b'0') { return; }
        let summary = self.bcard.as_ref().filter(|c| c.commit.hash == hash).map(|c| c.commit.summary.clone()).unwrap_or_default();
        self.blame_dismiss();
        self.open_commit_diff(hash.to_string(), file.to_string(), summary, cx);
    }

    pub fn blame_card(&self, p: Palette, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let card = self.bcard.as_ref()?;
        let CardAnchor::Editor { x, y, .. } = card.anchor else { return None };
        let b = self.tb();
        let (w, h) = (f32::from(b.size.width), f32::from(b.size.height));
        let cw = CARD_W.min((w - 16.0).max(240.0));
        let left = (x - 24.0).clamp(8.0, (w - cw - 8.0).max(8.0));
        let flip = y > h * 0.5;
        let offset = if flip { (h - y + 6.0).max(8.0) } else { (y + LINE_H * 0.5 + 6.0).max(8.0) };
        let max_card_h = if flip {
            (y - 14.0).max(120.0)
        } else {
            (h - (y + LINE_H * 0.5 + 6.0) - 8.0).max(120.0)
        }
        .min((h - 16.0).max(120.0));
        Some(self.render_commit_card(card, left, flip, offset, cw, max_card_h, p, cx))
    }

    pub fn history_commit_card(&self, p: Palette, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        if !self.side_changes || self.git_root.is_none() { return None; }
        let card = self.bcard.as_ref()?;
        let CardAnchor::History { index, y } = card.anchor else { return None };
        if !self.gv.commits.get(index).is_some_and(|gc| gc.hash == card.commit.hash) { return None; }
        let (vw, vh) = (self.vp_w, self.vp_h);
        if vw <= 0.0 || vh <= 0.0 { return None; }
        let cw = CARD_W.min((vw - 16.0).max(240.0));
        let left = (self.sidebar_w + 6.0).clamp(8.0, (vw - cw - 8.0).max(8.0));
        let flip = y > vh * 0.55;
        let (offset, max_card_h) = if !flip {
            let off = (y - 16.0).clamp(40.0, (vh - STATUS_H - 128.0).max(40.0));
            (off, (vh - off - STATUS_H - 8.0).max(120.0))
        } else {
            let off = (vh - y - 16.0).clamp(STATUS_H + 8.0, (vh - 160.0).max(STATUS_H + 8.0));
            (off, (vh - off - 40.0).max(120.0))
        };
        Some(self.render_commit_card(card, left, flip, offset, cw, max_card_h, p, cx))
    }

    #[allow(clippy::too_many_arguments)]
    fn render_commit_card(&self, card: &Card, left: f32, flip: bool, offset: f32, cw: f32, max_card_h: f32, p: Palette, cx: &mut Context<Self>) -> Stateful<Div> {
        let c = &card.commit;
        let dark = self.mode.is_dark();
        let det = (!c.uncommitted).then(|| self.bdetails.get(&c.hash)).flatten();
        let loading = !c.uncommitted && self.bdetail_loading.contains(&c.hash);
        let who = if c.uncommitted { "You".to_string() } else { c.author.clone() };
        let email = det.map(|d| d.email.as_str()).filter(|e| !e.is_empty()).unwrap_or(c.email.as_str());
        let author_tip = if c.uncommitted {
            "Local uncommitted changes".to_string()
        } else if email.is_empty() {
            format!("Author: {who}")
        } else {
            format!("Author: {who} <{email}>")
        };
        let abs = if c.uncommitted { String::new() } else { abs_time(c.time) };
        let when = if c.uncommitted {
            "Not committed yet".to_string()
        } else if abs.is_empty() {
            rel_time(now(), c.time)
        } else {
            format!("{} ({})", rel_time(now(), c.time), abs)
        };
        let msg = if c.uncommitted {
            "Uncommitted changes".to_string()
        } else {
            det.map(|d| d.message.as_str()).filter(|m| !m.is_empty()).unwrap_or(&c.summary).to_string()
        };
        let add_col: Hsla = rgb(if dark { 0x73c991 } else { 0x1a7f37 }).into();
        let del_col: Hsla = rgb(if dark { 0xf14c4c } else { 0xcf222e }).into();
        let tag_col: Hsla = p.warn;
        let mut el = v_flex()
            .id("bcard")
            .occlude()
            .absolute()
            .left(px(left))
            .w(px(cw))
            .max_h(px(max_card_h))
            .overflow_hidden()
            .p_3()
            .gap_2()
            .rounded(px(RADIUS))
            .bg(p.panel)
            .border_1()
            .border_color(p.border)
            .shadow_md()
            .font_family(theme::ui_font())
            .text_size(px(12.5))
            .text_color(p.fg)
            .cursor_default()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_hover(cx.listener(|n, on: &bool, _, cx| {
                n.bcard_hover = *on;
                if *on { n.bclose_seq += 1; } else { n.blame_close_later(cx); }
            }));
        el = if flip {
            el.bottom(px(offset))
        } else {
            el.top(px(offset))
        };

        let header = h_flex()
            .flex_none()
            .flex_wrap()
            .items_center()
            .gap_x(px(6.))
            .gap_y(px(2.))
            .child(
                div()
                    .id("bc-avatar")
                    .tooltip(crate::tip(author_tip.clone()))
                    .w(px(20.))
                    .h(px(20.))
                    .flex_none()
                    .rounded_full()
                    .bg(avatar_color(&who))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(11.))
                    .text_color(rgb(0xffffff))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(initial(&who)),
            )
            .child(
                div()
                    .id("bc-author")
                    .tooltip(crate::tip(author_tip))
                    .min_w_0()
                    .max_w(px(180.))
                    .truncate()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(if c.uncommitted { who } else { format!("{who},") }),
            )
            .child(
                h_flex()
                    .id("bc-when")
                    .min_w_0()
                    .max_w_full()
                    .items_center()
                    .gap_1()
                    .text_xs()
                    .text_color(p.fg_dim)
                    .tooltip(crate::tip(if c.uncommitted {
                        "This line has local changes that have not been committed yet".to_string()
                    } else if abs.is_empty() {
                        "When this line was last changed".to_string()
                    } else {
                        format!("Committed on {abs}")
                    }))
                    .when(!c.uncommitted, |d| {
                        d.child(svg().path("pennib/clock.svg").w(px(12.)).h(px(12.)).flex_none().text_color(p.fg_dim))
                    })
                    .child(div().min_w_0().truncate().child(when)),
            );

        let mut msg_lines = msg.lines().take(14);
        let first_raw = msg_lines.next().unwrap_or("");
        let (first_line, first_dim) = if first_raw.is_empty() {
            ("(no commit message)".to_string(), true)
        } else {
            (first_raw.to_string(), false)
        };
        let rest_lines: Vec<String> = msg_lines.map(|l| l.to_string()).collect();
        let msg_box = v_flex()
            .min_h_0()
            .flex_shrink(1.0)
            .max_h(px(160.))
            .overflow_hidden()
            .gap(px(2.))
            .child(div().text_color(if first_dim { p.fg_dim } else { p.fg }).child(first_line))
            .children(rest_lines.into_iter().map(|l| div().min_h(px(8.)).text_xs().text_color(p.fg_dim).child(l)));

        el = el.child(header).child(msg_box);

        if !c.uncommitted {
            el = el.child(div().h(px(1.)).w_full().flex_none().bg(p.border));
            if let Some(st) = det.and_then(|d| d.stat.as_ref()) {
                let is_merge = det.is_some_and(|d| d.parents > 1);
                let plur = |n: u64, one: &'static str, many: &'static str| if n == 1 { one } else { many };
                let stat_tip = if st.files == 0 && st.insertions == 0 && st.deletions == 0 {
                    "This commit has no file changes".to_string()
                } else {
                    let base = format!(
                        "{} {} changed, {} {}(+), {} {}(-)",
                        st.files,
                        plur(st.files as u64, "file", "files"),
                        st.insertions,
                        plur(st.insertions, "insertion", "insertions"),
                        st.deletions,
                        plur(st.deletions, "deletion", "deletions"),
                    );
                    if is_merge { format!("{base} (compared to first parent)") } else { base }
                };
                let mut stat_row = h_flex().id("bc-stat").flex_none().flex_wrap().items_center().text_xs().tooltip(crate::tip(stat_tip));
                if st.files == 0 && st.insertions == 0 && st.deletions == 0 {
                    stat_row = stat_row.text_color(p.fg_dim).child("No file changes");
                } else {
                    stat_row = stat_row.child(div().text_color(p.fg).child(format!("{} {} changed", st.files, plur(st.files as u64, "file", "files"))));
                    if st.insertions > 0 {
                        stat_row = stat_row
                            .child(div().text_color(p.fg_dim).child(", "))
                            .child(div().text_color(add_col).font_weight(FontWeight::MEDIUM).child(format!("{} {}(+)", st.insertions, plur(st.insertions, "insertion", "insertions"))));
                    }
                    if st.deletions > 0 {
                        stat_row = stat_row
                            .child(div().text_color(p.fg_dim).child(", "))
                            .child(div().text_color(del_col).font_weight(FontWeight::MEDIUM).child(format!("{} {}(-)", st.deletions, plur(st.deletions, "deletion", "deletions"))));
                    }
                }
                el = el.child(stat_row);
            } else if loading {
                el = el.child(
                    div()
                        .id("bc-stat-load")
                        .tooltip(crate::tip("Loading commit diff statistics from git"))
                        .text_xs()
                        .text_color(p.fg_dim)
                        .child("Loading commit stats…"),
                );
            } else if det.is_some() {
                el = el.child(
                    div()
                        .id("bc-stat-na")
                        .tooltip(crate::tip("Could not read diff statistics for this commit"))
                        .text_xs()
                        .text_color(p.fg_dim)
                        .child("Commit diff stats unavailable"),
                );
            }

            if let Some(d) = det.filter(|d| !d.refs.is_empty()) {
                el = el.child(div().h(px(1.)).w_full().flex_none().bg(p.border));
                let shown = d.refs.iter().take(MAX_REF_PILLS).enumerate();
                let mut refs_row = h_flex().flex_none().flex_wrap().items_center().gap(px(6.));
                for (ri, r) in shown {
                    let (bg, border, fg, icon, rtip) = match r.kind {
                        RefKind::CurrentBranch => (
                            p.accent,
                            p.accent,
                            rgb(0xffffff).into(),
                            "pennib/git-branch.svg",
                            format!("Current branch: {}", r.name),
                        ),
                        RefKind::LocalBranch => (
                            add_col.opacity(dark.then_some(0.18).unwrap_or(0.12)),
                            add_col.opacity(0.45),
                            add_col,
                            "pennib/git-branch.svg",
                            format!("Local branch containing this commit: {}", r.name),
                        ),
                        RefKind::Tag => (
                            tag_col.opacity(dark.then_some(0.18).unwrap_or(0.12)),
                            tag_col.opacity(0.45),
                            tag_col,
                            "pennib/tag.svg",
                            format!("Tag pointing to this commit: {}", r.name),
                        ),
                        RefKind::RemoteBranch => (
                            p.hover,
                            p.border,
                            p.fg_dim,
                            "pennib/git-branch.svg",
                            format!("Remote branch containing this commit: {}", r.name),
                        ),
                    };
                    refs_row = refs_row.child(
                        h_flex()
                            .id(("bc-ref", ri))
                            .tooltip(crate::tip(rtip))
                            .h(px(20.))
                            .px(px(7.))
                            .gap(px(4.))
                            .items_center()
                            .rounded_full()
                            .bg(bg)
                            .border_1()
                            .border_color(border)
                            .text_xs()
                            .text_color(fg)
                            .font_weight(FontWeight::MEDIUM)
                            .child(svg().path(icon).w(px(11.)).h(px(11.)).flex_none().text_color(fg))
                            .child(div().min_w_0().max_w(px(160.)).truncate().child(r.name.clone())),
                    );
                }
                if d.refs.len() > MAX_REF_PILLS {
                    let rest: Vec<&str> = d.refs[MAX_REF_PILLS..].iter().map(|r| r.name.as_str()).collect();
                    let extra = rest.len();
                    refs_row = refs_row.child(
                        div()
                            .id("bc-ref-more")
                            .tooltip(crate::tip(format!("Also in: {}", rest.join(", "))))
                            .h(px(20.))
                            .px(px(6.))
                            .flex()
                            .items_center()
                            .rounded_full()
                            .bg(p.hover)
                            .border_1()
                            .border_color(p.border)
                            .text_xs()
                            .text_color(p.fg_dim)
                            .child(format!("+{extra}")),
                    );
                }
                el = el.child(refs_row);
            }

            let (h1, f1) = (c.hash.clone(), c.file.clone());
            let parents = det.map(|d| d.parents).unwrap_or(1);
            el = el.child(div().h(px(1.)).w_full().flex_none().bg(p.border)).child(
                h_flex()
                    .flex_none()
                    .items_center()
                    .gap_2()
                    .child(
                        h_flex()
                            .id("bc-hash")
                            .h(px(24.))
                            .px(px(6.))
                            .gap(px(4.))
                            .items_center()
                            .rounded(px(theme::CTRL))
                            .cursor_pointer()
                            .hover(|d| d.bg(p.hover))
                            .font_family(theme::mono_font())
                            .text_size(px(11.5))
                            .text_color(add_col)
                            .tooltip(crate::tip(format!("Commit {} — click to copy full hash", c.hash)))
                            .on_click(cx.listener(|n, _, _, cx| n.copy_hash(cx)))
                            .child(svg().path("pennib/git-commit.svg").w(px(13.)).h(px(13.)).flex_none().text_color(add_col))
                            .child(c.short().to_string()),
                    )
                    .child(
                        div()
                            .id("bc-copy")
                            .w(px(24.))
                            .h(px(24.))
                            .flex()
                            .flex_none()
                            .items_center()
                            .justify_center()
                            .rounded(px(theme::CTRL))
                            .cursor_pointer()
                            .hover(|d| d.bg(p.hover))
                            .tooltip(crate::tip(if card.copied { "Copied full commit hash" } else { "Copy full commit hash" }))
                            .on_click(cx.listener(|n, _, _, cx| n.copy_hash(cx)))
                            .child(
                                svg()
                                    .path(if card.copied { "pennib/check.svg" } else { "pennib/copy.svg" })
                                    .w(px(13.))
                                    .h(px(13.))
                                    .text_color(if card.copied { add_col } else { p.fg_dim }),
                            ),
                    )
                    .child(div().w(px(1.)).h(px(14.)).flex_none().bg(p.border))
                    .child(match card.anchor {
                        CardAnchor::Editor { .. } => div()
                            .id("bc-show")
                            .h(px(24.))
                            .px(px(10.))
                            .flex()
                            .flex_none()
                            .items_center()
                            .rounded(px(theme::CTRL))
                            .bg(p.accent)
                            .text_xs()
                            .text_color(rgb(0xffffff))
                            .font_weight(FontWeight::MEDIUM)
                            .cursor_pointer()
                            .hover(|d| d.bg(p.accent.opacity(0.9)))
                            .tooltip(crate::tip("Open this commit's changes to the file in a diff tab"))
                            .on_click(cx.listener(move |n, _, _, cx| n.show_commit(&h1, &f1, cx)))
                            .child("Show commit"),
                        CardAnchor::History { index, .. } => div()
                            .id("bc-show")
                            .h(px(24.))
                            .px(px(10.))
                            .flex()
                            .flex_none()
                            .items_center()
                            .rounded(px(theme::CTRL))
                            .bg(p.accent)
                            .text_xs()
                            .text_color(rgb(0xffffff))
                            .font_weight(FontWeight::MEDIUM)
                            .cursor_pointer()
                            .hover(|d| d.bg(p.accent.opacity(0.9)))
                            .tooltip(crate::tip("Show or hide the files changed in this commit (right-click the row to compare)"))
                            .on_click(cx.listener(move |n, _, _, cx| {
                                n.blame_dismiss();
                                n.gv_toggle_commit(index, cx);
                            }))
                            .child(if self.gv.open == Some(index) { "Hide files" } else { "Show files" }),
                    })
                    .child(div().flex_1())
                    .when(parents > 1, |d| {
                        d.child(
                            div()
                                .id("bc-merge")
                                .tooltip(crate::tip(format!("Merge commit with {parents} parents; stats are compared to the first parent")))
                                .h(px(20.))
                                .px(px(6.))
                                .flex()
                                .flex_none()
                                .items_center()
                                .rounded_full()
                                .bg(p.hover)
                                .border_1()
                                .border_color(p.border)
                                .text_xs()
                                .text_color(p.fg_dim)
                                .child("Merge"),
                        )
                    }),
            );
        }
        el
    }
}

#[cfg(test)]
mod tests {
    use super::{details, inline_text, parse, rel_time, run, throttle_ms, too_big, BlameState, Commit, MIN_GAP};
    use crate::patch::tests::Scratch;

    const A: &str = "1111111111111111111111111111111111111111";
    const B: &str = "2222222222222222222222222222222222222222";
    const Z: &str = "0000000000000000000000000000000000000000";

    fn meta(author: &str, time: i64, summary: &str, file: &str, boundary: bool) -> String {
        format!("author {author}\nauthor-mail <a@b>\nauthor-time {time}\nauthor-tz +0700\ncommitter x\ncommitter-time {time}\nsummary {summary}\n{}filename {file}\n", if boundary { "boundary\n" } else { "" })
    }

    #[test]
    fn groups_and_interning() {
        let s = format!("{A} 1 1 2\n{}\tone\n{A} 2 2\n\ttwo\n{B} 1 3 1\n{}\tthree\n{A} 3 4 1\n\tfour\n", meta("Ann", 1000, "first", "f.txt", false), meta("Bob", 2000, "second", "f.txt", false));
        let d = parse(s.as_bytes());
        assert_eq!(d.commits.len(), 2, "A is interned once");
        assert_eq!(d.lines, vec![0, 0, 1, 0]);
        assert_eq!(d.at(0).unwrap().author, "Ann");
        assert_eq!(d.at(2).unwrap().summary, "second");
        assert!(d.first(0) && !d.first(1) && d.first(2) && d.first(3));
        assert!(d.at(2).unwrap().age > d.at(0).unwrap().age, "newer is brighter");
        assert_eq!(d.at(0).unwrap().short(), "1111111");
    }

    #[test]
    fn boundary_uncommitted_unicode_rename() {
        let s = format!("{A} 1 1 1\n{}\ta\n{Z} 2 2 1\nauthor External file (--contents)\nauthor-time 5\nsummary Version of f.txt from f.txt\nfilename f.txt\n\tb\n{B} 3 3 1\n{}\tc\n",
            meta("Nguyễn Văn Á 日本", 1000, "đầu tiên ✓", "old name.txt", true), meta("Zoë", 3000, "move", "f.txt", false));
        let d = parse(s.as_bytes());
        let a = d.at(0).unwrap();
        assert!(a.boundary && a.author == "Nguyễn Văn Á 日本" && a.summary == "đầu tiên ✓" && a.file == "old name.txt");
        let u = d.at(1).unwrap();
        assert!(u.uncommitted && u.author == "You" && u.summary == "Not committed yet");
        assert_eq!(inline_text(u, 10), "Not committed yet");
        assert_eq!(d.at(2).unwrap().author, "Zoë");
    }

    #[test]
    fn content_may_look_like_header() {
        let s = format!("{A} 1 1 1\n{}\t{B} 9 9 9\n{A} 2 2 1\n\tauthor evil\n", meta("Ann", 1, "s", "f", false));
        let d = parse(s.as_bytes());
        assert_eq!((d.commits.len(), d.lines.clone()), (1, vec![0, 0]));
        assert_eq!(d.commits[0].author, "Ann");
    }

    #[test]
    fn relative_time() {
        let n = 10_000_000;
        let r = |s: i64| rel_time(n, n - s);
        assert_eq!(r(5), "just now");
        assert_eq!(r(-30), "just now");
        assert_eq!(r(60), "1 minute ago");
        assert_eq!(r(5 * 60), "5 minutes ago");
        assert_eq!(r(3600), "1 hour ago");
        assert_eq!(r(5 * 3600), "5 hours ago");
        assert_eq!(r(86400), "1 day ago");
        assert_eq!(r(3 * 86400), "3 days ago");
        assert_eq!(r(14 * 86400), "2 weeks ago");
        assert_eq!(r(95 * 86400), "3 months ago");
        assert_eq!(r(400 * 86400), "1 year ago");
        assert_eq!(r(900 * 86400), "2 years ago");
        let c = Commit { author: "Ann".into(), time: n - 95 * 86400, summary: "fix".into(), ..Default::default() };
        assert_eq!(inline_text(&c, n), "Ann, 3 months ago \u{2022} fix");
    }

    #[test]
    fn rel_time_extreme() {
        assert_eq!(rel_time(i64::MAX, i64::MIN), "292277026596 years ago".replace("292277026596", &(i64::MAX / (365 * 86_400)).to_string()));
        assert_eq!(rel_time(i64::MIN, i64::MAX), "just now");
        assert_eq!(rel_time(0, i64::MIN), format!("{} years ago", i64::MAX / (365 * 86_400)));
        let d = parse(format!("{A} 1 1 1\n{}\ta\n{B} 2 2 1\n{}\tb\n", meta("a", i64::MIN, "s", "f", false), meta("b", i64::MAX, "s", "f", false)).as_bytes());
        assert!(d.commits.iter().all(|c| c.age.is_finite()));
    }

    #[test]
    fn throttle_and_limits() {
        assert_eq!(throttle_ms(400, None), 400);
        assert_eq!(throttle_ms(400, Some(MIN_GAP * 2)), 400);
        assert_eq!(throttle_ms(400, Some(std::time::Duration::from_secs(1))), (MIN_GAP - std::time::Duration::from_secs(1)).as_millis() as u64);
        assert!(too_big(super::MAX_BYTES + 1, 1) && too_big(1, super::MAX_LINES + 1) && !too_big(10, 10));
    }

    #[test]
    fn generation_discards_stale_and_requeues() {
        let mut b = BlameState::default();
        assert!(b.touch(), "first touch starts a job");
        let g = b.snapshot();
        assert!(!b.touch(), "touch during a run only marks again");
        assert_eq!(b.finish(g), (false, true), "stale result dropped, rerun requested");
        assert!(b.touch());
        let g = b.snapshot();
        assert_eq!(b.finish(g), (true, false));
        assert!(!b.running);
    }

    #[test]
    fn contents_marks_unsaved_lines() {
        let s = Scratch::new("blame");
        let g = |a: &[&str]| crate::patch::tests::git(&s.0, a).unwrap();
        g(&["config", "user.email", "t@e.st"]);
        g(&["config", "user.name", "Tess Ter"]);
        std::fs::write(s.0.join("f.txt"), "a\nb\nc\n").unwrap();
        g(&["add", "."]);
        g(&["commit", "-q", "-m", "first commit"]);
        let d = run(&s.0, "f.txt", None).unwrap();
        assert_eq!(d.lines.len(), 3);
        assert!(d.commits.iter().all(|c| !c.uncommitted) && d.commits[0].author == "Tess Ter" && d.commits[0].summary == "first commit" && d.commits[0].boundary);
        // unsaved buffer: line 2 edited, line 4 new
        let d = run(&s.0, "f.txt", Some(b"a\nB\nc\nnew\n")).unwrap();
        assert_eq!(d.lines.len(), 4);
        assert!(!d.at(0).unwrap().uncommitted && d.at(1).unwrap().uncommitted && !d.at(2).unwrap().uncommitted && d.at(3).unwrap().uncommitted);
        // rename keeps history, filename = path at the commit
        g(&["mv", "f.txt", "g.txt"]);
        g(&["commit", "-q", "-m", "rename"]);
        let d = run(&s.0, "g.txt", None).unwrap();
        assert_eq!(d.commits.len(), 1);
        assert_eq!(d.commits[0].file, "f.txt");
        // not tracked -> error
        std::fs::write(s.0.join("n.txt"), "x\n").unwrap();
        assert!(run(&s.0, "n.txt", None).is_err());
        assert!(details(&s.0, &d.commits[0].hash).unwrap().message.contains("first commit"));
        assert!(details(&s.0, "--output=x").is_none());
    }
}

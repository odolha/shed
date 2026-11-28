//! A project tab's search (a child module of `project_view.rs`): the popup
//! over the tab that searches the files' text, their names, or both
//! (Ctrl+Shift+F, Ctrl+P, Shift twice, Ctrl+F outside the editor), and the
//! results panel under the editor a search's results can move to (Open in
//! Panel), which stays while you work and searches again on Refresh.
//!
//! Text is searched by `shed_project::search` on threads, file by file (for
//! another workspace's project, by its `Search` topic: `project_remote.rs`);
//! names are ranked by `shed_project::fuzzy` (there, its `QuickOpen` call).
//! A search's results are a `TextRun`, which the popup or the panel owns
//! (`Target`); a run dropped is cancelled.

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, App, ClickEvent, Context, Entity, FocusHandle, Focusable, HighlightStyle, KeyDownEvent, Modifiers, MouseButton,
    MouseDownEvent, PromptLevel, ScrollStrategy, Stateful, StyledText, Subscription, Task, UniformListScrollHandle,
    Window, div, prelude::*, px, relative, svg, uniform_list,
};
use shed_model::Rgb;
use shed_project::search::{FileHits, Hit, Query};

use super::{Content, MAX_OPEN, OpenFile, ProjectView, ROW_HEIGHT, SEARCH_LIMIT, remote, syntax_color};
use crate::assets::icon;
use crate::line_editor::LineEditor;
use crate::menu;
use crate::theme::{UiColors, current_ui, hsla, hsla_alpha};

/// File names listed in File Names, and before the text in Both.
const NAMES: usize = 50;
const NAMES_IN_BOTH: usize = 6;
/// Lines of the preview on each side of a match (more after it near
/// the top of the file).
const AROUND: usize = 4;
/// Shift held no longer than this is a tap, and a second tap must start
/// within this of the first one ending.
const TAP: Duration = Duration::from_millis(300);
/// The results panel's height, at first and at least.
const PANEL_HEIGHT: f32 = 240.0;
const PANEL_MIN: f32 = 90.0;

/// What the popup searches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Scope {
    /// The files' text.
    Text,
    /// The files' names (paths), fuzzily, as `pv` finds `project_view.rs`.
    Names,
    /// Names first (a few), then text.
    Both,
}

impl Scope {
    const ALL: [Scope; 3] = [Scope::Text, Scope::Names, Scope::Both];

    /// The next scope (Tab), or the one before (Shift+Tab).
    fn next(self, back: bool) -> Scope {
        let i = Self::ALL.iter().position(|s| *s == self).unwrap_or(0);
        Self::ALL[(i + if back { 2 } else { 1 }) % 3]
    }

    pub fn text(self) -> bool {
        self != Scope::Names
    }
}

/// Where a text search's results go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Target {
    Popup,
    Panel,
}

/// A search in the files' text: what is asked and what was found so far.
pub(super) struct TextRun {
    pub query: Query,
    /// Files with matches, by path.
    pub results: Vec<FileHits>,
    /// What a list shows: a file, or one of its hits.
    pub rows: Vec<(usize, Option<usize>)>,
    pub cancel: Arc<AtomicBool>,
    pub running: bool,
    pub error: Option<String>,
    task: Option<Task<()>>,
}

impl TextRun {
    fn new(query: Query) -> TextRun {
        TextRun { query, results: Vec::new(), rows: Vec::new(), cancel: Arc::default(), running: false, error: None, task: None }
    }

    /// A file's hits, in their place by path.
    pub fn insert(&mut self, found: FileHits) {
        let at = self.results.partition_point(|r| r.path < found.path);
        self.results.insert(at, found);
        self.rows = self.results.iter().enumerate().flat_map(|(f, r)| std::iter::once((f, None)).chain((0..r.hits.len()).map(move |h| (f, Some(h))))).collect();
    }

    fn lines(&self) -> usize {
        self.results.iter().map(|r| r.hits.len()).sum()
    }

    /// A hit, with its file (relative to the project).
    fn hit(&self, file: usize, hit: usize) -> Option<(PathBuf, Hit)> {
        let found = self.results.get(file)?;
        Some((found.path.clone(), found.hits.get(hit)?.clone()))
    }

    /// How the search stands, in words.
    fn status(&self) -> String {
        let n = self.lines();
        match (&self.error, self.running, n) {
            (Some(e), _, _) => e.lines().last().unwrap_or("").to_string(),
            (None, true, 0) => "Searching…".into(),
            (None, true, n) => format!("{n} lines so far…"),
            (None, false, 0) if !self.query.text.is_empty() => "No matches".into(),
            (None, false, 0) => String::new(),
            (None, false, n) => format!("{n} lines in {} files{}", self.results.len(), if n >= SEARCH_LIMIT { " (stopped at the limit)" } else { "" }),
        }
    }
}

impl Drop for TextRun {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

/// A line of the popup's list.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Item {
    /// A heading, in Both: the names, or the text.
    Section(Scope),
    /// A file whose name matched.
    Name(usize),
    /// A file with text that matched, then its lines.
    File(usize),
    Hit(usize, usize),
}

/// What an item is, to find it again as results come in.
enum ItemKey {
    Name(PathBuf),
    File(PathBuf),
    Hit(PathBuf, usize),
}

/// A line's colours, by byte range.
type Colours = Vec<(Range<usize>, Rgb)>;

/// The lines around the selected match, coloured.
pub(super) struct Preview {
    rel: PathBuf,
    /// The match's line (from 0), and the first line shown.
    pub line: usize,
    first: usize,
    /// Each line as shown (tabs as spaces), with its colours by byte.
    pub lines: Vec<(String, Colours)>,
    /// The matches in the match's line, by byte of the line as shown.
    marks: Vec<Range<usize>>,
}

/// The search popup. It stays (hidden) once closed: opening it again
/// brings back its query, scope and toggles, and searches again.
pub(super) struct Popup {
    pub shown: bool,
    pub query: Entity<LineEditor>,
    pub replace: Entity<LineEditor>,
    pub scope: Scope,
    /// Text or Both, as last chosen: what Ctrl+Shift+F opens.
    pub text_scope: Scope,
    pub regex: bool,
    pub case_sensitive: bool,
    pub whole_word: bool,
    /// Files whose names matched (relative), with the matched chars of each.
    pub names: Vec<(PathBuf, Vec<u32>)>,
    /// What `names` are for: the text, and how many were asked for.
    pub names_for: Option<(String, usize)>,
    /// Asking another workspace for them.
    pub names_task: Option<Task<()>>,
    /// The text search (not in File Names).
    pub text: Option<TextRun>,
    pub items: Vec<Item>,
    pub selected: usize,
    /// Moved by hand: the selection stays on its line as results come.
    moved: bool,
    scroll: UniformListScrollHandle,
    pub preview: Option<Preview>,
    /// The file and line the preview is being made for.
    preview_for: Option<(PathBuf, usize)>,
    preview_task: Option<Task<()>>,
    /// The file last read for a preview (relative), and its text.
    preview_file: Option<(PathBuf, Arc<String>)>,
    _subs: Vec<Subscription>,
}

impl Popup {
    fn query_of(&self, cx: &App) -> Query {
        Query { text: self.query.read(cx).text().to_string(), regex: self.regex, case_sensitive: self.case_sensitive, whole_word: self.whole_word }
    }

    fn key(&self, i: usize) -> Option<ItemKey> {
        let text = self.text.as_ref();
        Some(match *self.items.get(i)? {
            Item::Section(_) => return None,
            Item::Name(n) => ItemKey::Name(self.names.get(n)?.0.clone()),
            Item::File(f) => ItemKey::File(text?.results.get(f)?.path.clone()),
            Item::Hit(f, h) => ItemKey::Hit(text?.results.get(f)?.path.clone(), text?.results.get(f)?.hits.get(h)?.line),
        })
    }

    /// Whether item `i` is the one `key` names (without copying its path).
    fn is(&self, i: usize, key: &ItemKey) -> bool {
        let file = |f: usize| self.text.as_ref().and_then(|r| r.results.get(f));
        match (self.items.get(i), key) {
            (Some(Item::Name(n)), ItemKey::Name(p)) => self.names.get(*n).is_some_and(|(r, _)| r == p),
            (Some(Item::File(f)), ItemKey::File(p)) => file(*f).is_some_and(|r| &r.path == p),
            (Some(Item::Hit(f, h)), ItemKey::Hit(p, line)) => file(*f).is_some_and(|r| &r.path == p && r.hits.get(*h).is_some_and(|h| h.line == *line)),
            _ => false,
        }
    }

    /// Where the selection starts: the first name or matching line.
    fn first(&self) -> usize {
        self.items
            .iter()
            .position(|i| matches!(i, Item::Name(_) | Item::Hit(..)))
            .or_else(|| self.items.iter().position(|i| !matches!(i, Item::Section(_))))
            .unwrap_or(0)
    }
}

/// The results panel under the editor: a search's results, moved there.
pub(super) struct ResultsPanel {
    pub run: TextRun,
    /// The line last opened from it.
    pub selected: Option<usize>,
    scroll: UniformListScrollHandle,
    pub focus: FocusHandle,
}

/// Shift pressed and let go twice in quick succession, nothing else
/// between: JetBrains' "search everywhere". Fed every change of the
/// modifiers and every other key; a shortcut with Shift, or Shift held to
/// type capitals, is no tap.
#[derive(Default)]
pub(super) struct ShiftTaps {
    /// Shift alone went down then, nothing else since.
    down: Option<Instant>,
    /// A tap ended then.
    last: Option<Instant>,
    was: Modifiers,
}

impl ShiftTaps {
    /// The modifiers changed: whether that ended a second tap.
    pub fn modifiers(&mut self, m: Modifiers, now: Instant) -> bool {
        let only_shift = |m: &Modifiers| m.shift && !m.control && !m.alt && !m.platform && !m.function;
        let none = |m: &Modifiers| !m.shift && !m.control && !m.alt && !m.platform && !m.function;
        let was = std::mem::replace(&mut self.was, m);
        if was == m {
            return false;
        }
        if only_shift(&m) && none(&was) {
            if self.last.is_some_and(|t| now.duration_since(t) > TAP) {
                self.last = None;
            }
            self.down = Some(now);
            return false;
        }
        if none(&m) && only_shift(&was) {
            let Some(down) = self.down.take().filter(|d| now.duration_since(*d) <= TAP) else {
                self.last = None;
                return false;
            };
            if self.last.take().is_some_and(|t| down.duration_since(t) <= TAP) {
                return true;
            }
            self.last = Some(now);
            return false;
        }
        // Another modifier with it: a shortcut, not a tap.
        self.down = None;
        self.last = None;
        false
    }

    /// Any other key, or a click: no tap.
    pub fn other(&mut self) {
        self.down = None;
        self.last = None;
    }
}

impl ProjectView {
    /// Shows the search popup in `scope` (`None`: Text or Both, as last
    /// chosen), the keyboard in its field. Opened afresh, its query is the
    /// editor's selection if there is one, else the last query, selected.
    pub(super) fn open_popup(&mut self, scope: Option<Scope>, window: &mut Window, cx: &mut Context<Self>) {
        let selected = self
            .active
            .and_then(|i| self.open.get(i))
            .and_then(OpenFile::view)
            .map(|v| v.read(cx).buffer.selected_text())
            .filter(|t| !t.is_empty() && !t.contains('\n'));
        if self.find.is_none() {
            let query = cx.new(|cx| LineEditor::new(String::new(), cx).without_hint());
            let replace = cx.new(|cx| LineEditor::new(String::new(), cx).without_hint());
            let subs = vec![cx.observe(&query, |this, _, cx| this.refresh_popup(cx))];
            self.find = Some(Popup {
                shown: false,
                query,
                replace,
                scope: Scope::Text,
                text_scope: Scope::Text,
                regex: false,
                case_sensitive: false,
                whole_word: false,
                names: Vec::new(),
                names_for: None,
                names_task: None,
                text: None,
                items: Vec::new(),
                selected: 0,
                moved: false,
                scroll: UniformListScrollHandle::new(),
                preview: None,
                preview_for: None,
                preview_task: None,
                preview_file: None,
                _subs: subs,
            });
        }
        let p = self.find.as_mut().unwrap();
        let scope = scope.unwrap_or(p.text_scope);
        p.scope = scope;
        if scope.text() {
            p.text_scope = scope;
        }
        if !p.shown {
            p.shown = true;
            p.moved = false;
            // Searched again: the files may have changed meanwhile.
            p.text = None;
            p.names_for = None;
            p.preview_file = None;
            let text = selected.unwrap_or_else(|| p.query.read(cx).text().to_string());
            p.query.update(cx, |q, cx| *q = LineEditor::selected(text, cx).without_hint());
        }
        window.focus(&p.query.read(cx).focus_handle(cx), cx);
        self.refresh_popup(cx);
        cx.notify();
    }

    pub(super) fn popup_shown(&self) -> bool {
        self.find.as_ref().is_some_and(|p| p.shown)
    }

    /// Hides the popup (keeping its query and choices); the editor takes the keyboard.
    pub(super) fn close_popup(&mut self, cx: &mut Context<Self>) {
        if let Some(p) = &mut self.find {
            p.shown = false;
            p.text = None;
            p.names_task = None;
            p.preview = None;
            p.preview_for = None;
            p.preview_task = None;
        }
        self.focus_editor = true;
        cx.notify();
    }

    fn set_scope(&mut self, scope: Scope, cx: &mut Context<Self>) {
        let Some(p) = &mut self.find else { return };
        p.scope = scope;
        if scope.text() {
            p.text_scope = scope;
        }
        p.moved = false;
        self.refresh_popup(cx);
        cx.notify();
    }

    fn toggle_popup_option(&mut self, which: u8, cx: &mut Context<Self>) {
        if let Some(p) = &mut self.find {
            match which {
                0 => p.case_sensitive = !p.case_sensitive,
                1 => p.whole_word = !p.whole_word,
                _ => p.regex = !p.regex,
            }
        }
        self.refresh_popup(cx);
        cx.notify();
    }

    /// Searches again for what the popup asks, where it changed: names at
    /// once, text a moment after typing pauses.
    pub(super) fn refresh_popup(&mut self, cx: &mut Context<Self>) {
        let Some(p) = &self.find else { return };
        if !p.shown {
            return;
        }
        let q = p.query_of(cx);
        let limit = match p.scope {
            Scope::Names => NAMES,
            Scope::Both => NAMES_IN_BOTH,
            Scope::Text => 0,
        };
        let want = (limit > 0).then(|| (q.text.clone(), limit));
        if p.names_for != want {
            let names = match &want {
                None => Some(Vec::new()),
                Some(_) if self.remote.is_some() => None,
                // Nothing typed: the files open here.
                Some((text, NAMES)) if text.trim().is_empty() => Some(
                    self.open.iter().filter(|f| !matches!(f.content, Content::Diff(_))).filter_map(|f| f.path.strip_prefix(&self.root).ok()).map(|r| (r.to_path_buf(), Vec::new())).collect(),
                ),
                Some((text, limit)) => Some(shed_project::fuzzy::rank(text, &self.files, *limit).into_iter().map(|(i, m)| (self.files[i].clone(), m)).collect()),
            };
            let p = self.find.as_mut().unwrap();
            p.names_for = want.clone();
            p.names_task = None;
            match names {
                Some(names) => p.names = names,
                None => {
                    if let Some((text, limit)) = want {
                        self.remote_names(text, limit, cx);
                    }
                }
            }
        }
        let p = self.find.as_mut().unwrap();
        if !p.scope.text() {
            p.text = None;
        } else if p.text.as_ref().map(|r| &r.query) != Some(&q) {
            p.text = Some(TextRun::new(q));
            self.start_text(Target::Popup, cx);
        }
        self.rebuild_items(cx);
    }

    fn run_mut(&mut self, target: Target) -> Option<&mut TextRun> {
        match target {
            Target::Popup => self.find.as_mut().and_then(|p| p.text.as_mut()),
            Target::Panel => self.results.as_mut().map(|r| &mut r.run),
        }
    }

    /// Searches (again) for the run's query, into `target`, a moment
    /// after typing pauses; results arrive file by file.
    pub(super) fn start_text(&mut self, target: Target, cx: &mut Context<Self>) {
        let (root, files, remote) = (self.root.clone(), self.files.clone(), self.remote.is_some());
        let Some(run) = self.run_mut(target) else { return };
        run.cancel.store(true, Ordering::Relaxed);
        let cancel = Arc::new(AtomicBool::new(false));
        run.cancel = cancel.clone();
        run.results.clear();
        run.rows.clear();
        let q = run.query.clone();
        run.error = shed_project::search::check(&q).err().filter(|_| !q.text.is_empty());
        run.running = run.error.is_none() && !q.text.is_empty();
        if !run.running {
            run.task = None;
            cx.notify();
            return;
        }
        let task = if remote {
            self.remote_search(q, target, cancel, cx)
        } else {
            Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(Duration::from_millis(120)).await;
                let (tx, rx) = async_channel::unbounded::<FileHits>();
                let finished = cancel.clone();
                cx.background_executor()
                    .spawn(async move {
                        // In unit tests the hits are handed on once all are
                        // found: the search's threads would wake this task
                        // from outside GPUI's test scheduler.
                        if cfg!(test) {
                            let found = std::sync::Mutex::new(Vec::new());
                            let _ = shed_project::search::search(&root, &files, &q, &finished, SEARCH_LIMIT, |f| found.lock().unwrap().push(f));
                            for f in found.into_inner().unwrap_or_default() {
                                let _ = tx.send_blocking(f);
                            }
                            return;
                        }
                        let _ = shed_project::search::search(&root, &files, &q, &finished, SEARCH_LIMIT, |f| {
                            let _ = tx.send_blocking(f);
                        });
                    })
                    .detach();
                while let Ok(found) = rx.recv().await {
                    if this.update(cx, |this, cx| this.text_found(target, &cancel, found, cx)).is_err() {
                        return;
                    }
                }
                this.update(cx, |this, cx| this.text_done(target, &cancel, None, cx)).ok();
            }))
        };
        if let Some(run) = self.run_mut(target) {
            run.task = task;
        }
        cx.notify();
    }

    /// A file's hits, for the search `cancel` belongs to (else it was replaced).
    pub(super) fn text_found(&mut self, target: Target, cancel: &Arc<AtomicBool>, found: FileHits, cx: &mut Context<Self>) {
        let Some(run) = self.run_mut(target).filter(|r| Arc::ptr_eq(&r.cancel, cancel)) else { return };
        run.insert(found);
        if target == Target::Popup {
            self.rebuild_items(cx);
        }
        cx.notify();
    }

    /// The search `cancel` belongs to has finished (with an error, from another workspace).
    pub(super) fn text_done(&mut self, target: Target, cancel: &Arc<AtomicBool>, error: Option<String>, cx: &mut Context<Self>) {
        let Some(run) = self.run_mut(target).filter(|r| Arc::ptr_eq(&r.cancel, cancel)) else { return };
        run.running = false;
        if error.is_some() {
            run.error = error;
        }
        cx.notify();
    }

    /// The popup's list again from its names and text results, the
    /// selection kept on its line if it was moved.
    pub(super) fn rebuild_items(&mut self, cx: &mut Context<Self>) {
        let Some(p) = &mut self.find else { return };
        let key = if p.moved { p.key(p.selected) } else { None };
        let both = p.scope == Scope::Both;
        let rows = p.text.as_ref().map_or(&[][..], |r| &r.rows[..]);
        let mut items = Vec::with_capacity(p.names.len() + rows.len() + 2);
        if both && !p.names.is_empty() {
            items.push(Item::Section(Scope::Names));
        }
        items.extend((0..p.names.len()).map(Item::Name));
        if both && !rows.is_empty() {
            items.push(Item::Section(Scope::Text));
        }
        items.extend(rows.iter().map(|&(f, h)| match h {
            None => Item::File(f),
            Some(h) => Item::Hit(f, h),
        }));
        p.items = items;
        let found = key.and_then(|k| (0..p.items.len()).find(|i| p.is(*i, &k)));
        p.selected = match found {
            Some(i) => i,
            None => {
                p.moved = false;
                p.first()
            }
        };
        self.update_preview(cx);
    }

    /// Moves the popup's selection by `by` lines (past headings).
    fn move_selection(&mut self, by: isize, cx: &mut Context<Self>) {
        let Some(p) = &mut self.find else { return };
        if p.items.is_empty() {
            return;
        }
        let last = p.items.len() as isize - 1;
        let mut i = (p.selected as isize + by).clamp(0, last);
        let step = if by < 0 { -1 } else { 1 };
        while matches!(p.items.get(i as usize), Some(Item::Section(_))) {
            i += step;
            if !(0..=last).contains(&i) {
                return;
            }
        }
        p.selected = i as usize;
        p.moved = true;
        p.scroll.scroll_to_item(p.selected, ScrollStrategy::Nearest);
        self.update_preview(cx);
        cx.notify();
    }

    fn select_item(&mut self, i: usize, cx: &mut Context<Self>) {
        if let Some(p) = &mut self.find {
            p.selected = i;
            p.moved = true;
        }
        self.update_preview(cx);
        cx.notify();
    }

    /// Opens what the popup's selection is: a file, or a file at a match
    /// (selected); the popup closes.
    pub(super) fn open_selected(&mut self, cx: &mut Context<Self>) {
        let Some(p) = &self.find else { return };
        let item = p.items.get(p.selected).copied();
        let text = p.text.as_ref();
        let pick = match item {
            Some(Item::Name(n)) => p.names.get(n).map(|(rel, _)| (rel.clone(), None)),
            Some(Item::File(f)) => text.and_then(|r| r.hit(f, 0)).map(|(rel, h)| (rel, Some(h))),
            Some(Item::Hit(f, h)) => text.and_then(|r| r.hit(f, h)).map(|(rel, h)| (rel, Some(h))),
            _ => None,
        };
        let Some((rel, hit)) = pick else { return };
        self.close_popup(cx);
        match hit {
            Some(hit) => self.open_hit(&rel, &hit, cx),
            None => self.open_path(self.root.join(rel), None, cx),
        }
    }

    /// Opens a file at a hit, its match selected.
    pub(super) fn open_hit(&mut self, rel: &Path, h: &Hit, cx: &mut Context<Self>) {
        let path = self.root.join(rel);
        self.open_path(path.clone(), None, cx);
        if self.open.iter().any(|f| f.path == path && matches!(f.content, Content::Loading)) {
            // Being read from another workspace: selected once it is there.
            let at = |byte: usize| h.text[..byte.min(h.text.len())].chars().count();
            let r = h.ranges.first().cloned().unwrap_or(0..0);
            self.remote_pending(&path, remote::Pending { at: Some((h.line, at(r.start))), select: Some((at(r.start), at(r.end))), focus: true });
            return;
        }
        if let Some(i) = self.open.iter().position(|f| f.path == path && f.view().is_some()) {
            self.set_md_viewing(i, false, cx);
        }
        let Some(view) = self.open.iter().find(|f| f.path == path).and_then(OpenFile::view).cloned() else { return };
        view.update(cx, |v, cx| {
            let line = v.buffer.line(h.line);
            let at = |byte: usize| {
                let mut b = (h.offset + byte).min(line.len());
                while !line.is_char_boundary(b) {
                    b -= 1;
                }
                line[..b].chars().count()
            };
            let start = v.buffer.line_start(h.line);
            let r = h.ranges.first().cloned().unwrap_or(0..0);
            v.go_to(h.line, at(r.start), cx);
            v.select(start + at(r.start)..start + at(r.end), cx);
        });
    }

    /// Keys in the popup, before its fields: moving, opening, scopes, toggles.
    pub(super) fn popup_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = &self.find else { return };
        let ks = &event.keystroke;
        let m = &ks.modifiers;
        let in_replace = p.replace.read(cx).focus_handle(cx).is_focused(window);
        match ks.key.as_str() {
            "escape" => self.close_popup(cx),
            "up" => self.move_selection(-1, cx),
            "down" => self.move_selection(1, cx),
            "pageup" => self.move_selection(-10, cx),
            "pagedown" => self.move_selection(10, cx),
            "enter" if m.secondary() => self.open_in_panel(cx),
            "enter" if in_replace => self.replace_all(window, cx),
            "enter" => self.open_selected(cx),
            "tab" if !m.control && !m.alt && !m.platform => {
                let scope = p.scope.next(m.shift);
                self.set_scope(scope, cx);
            }
            "h" if m.secondary() && !m.shift => {
                let target = if in_replace { p.query.clone() } else { p.replace.clone() };
                if p.scope == Scope::Names {
                    self.set_scope(Scope::Text, cx);
                }
                window.focus(&target.read(cx).focus_handle(cx), cx);
            }
            "c" if m.alt => self.toggle_popup_option(0, cx),
            "w" if m.alt => self.toggle_popup_option(1, cx),
            "r" if m.alt => self.toggle_popup_option(2, cx),
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }

    /// Replaces every match in every file the popup found, after asking.
    /// Files open with unsaved edits are left alone.
    pub(super) fn replace_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = &self.find else { return };
        let Some(run) = p.text.as_ref().filter(|r| !r.query.text.is_empty()) else { return };
        let q = run.query.clone();
        let with = p.replace.read(cx).text().to_string();
        let files: Vec<PathBuf> = run.results.iter().map(|r| self.root.join(&r.path)).collect();
        let count: usize = run.results.iter().flat_map(|r| &r.hits).map(|h| h.ranges.len()).sum();
        if files.is_empty() {
            return;
        }
        let answer = window.prompt(
            PromptLevel::Warning,
            &format!("Replace {count} matches in {} files?", files.len()),
            Some(&format!("“{}” becomes “{with}” in every file found. Files open here with unsaved changes are skipped.", q.text)),
            &["Replace All", "Cancel"],
            cx,
        );
        cx.spawn(async move |this, cx| {
            if !matches!(answer.await, Ok(0)) {
                return;
            }
            this.update(cx, |this, cx| this.replace_in(files, q, with, cx)).ok();
        })
        .detach();
    }

    /// Replaces the matches of `q` in `files`, but in those open with
    /// unsaved edits; then searches again.
    pub(super) fn replace_in(&mut self, files: Vec<PathBuf>, q: Query, with: String, cx: &mut Context<Self>) {
        if self.remote.is_some() {
            return self.remote_replace_all(files, q, with, cx);
        }
        let mut skipped = Vec::new();
        for path in &files {
            if let Some(i) = self.open.iter().position(|f| &f.path == path)
                && self.is_dirty(i, cx)
            {
                skipped.push(self.open[i].name());
                continue;
            }
            let Ok(text) = std::fs::read_to_string(path) else { continue };
            if let Ok((new, n)) = shed_project::search::replace(&text, &q, &with)
                && n > 0
            {
                let _ = std::fs::write(path, new);
            }
        }
        self.notice = (!skipped.is_empty()).then(|| format!("Not replaced in {} (unsaved changes)", skipped.join(", ")));
        self.start_text(Target::Popup, cx);
    }

    /// Moves the popup's text results into the panel under the editor
    /// (replacing what it had); a search still running there starts again.
    pub(super) fn open_in_panel(&mut self, cx: &mut Context<Self>) {
        let Some(p) = &mut self.find else { return };
        let Some(run) = p.text.take_if(|r| !r.query.text.is_empty()) else { return };
        let running = run.running;
        self.close_popup(cx);
        self.results = Some(ResultsPanel { run, selected: None, scroll: UniformListScrollHandle::new(), focus: cx.focus_handle() });
        if running {
            self.start_text(Target::Panel, cx);
        }
        cx.notify();
    }

    /// The panel's search, again: the files as they are now.
    pub(super) fn refresh_panel(&mut self, cx: &mut Context<Self>) {
        if let Some(r) = &mut self.results {
            r.selected = None;
        }
        self.start_text(Target::Panel, cx);
    }

    fn toggle_panel_option(&mut self, which: u8, cx: &mut Context<Self>) {
        let Some(r) = &mut self.results else { return };
        let q = &mut r.run.query;
        match which {
            0 => q.case_sensitive = !q.case_sensitive,
            1 => q.whole_word = !q.whole_word,
            _ => q.regex = !q.regex,
        }
        self.refresh_panel(cx);
    }

    pub(super) fn open_panel_row(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some(r) = &mut self.results else { return };
        let Some(&(f, h)) = r.run.rows.get(i) else { return };
        r.selected = Some(i);
        if let Some((rel, hit)) = r.run.hit(f, h.unwrap_or(0)) {
            self.open_hit(&rel, &hit, cx);
        }
        cx.notify();
    }

    /// Keys in the panel: Up and Down open the line above or below, Enter
    /// the one selected; Escape goes back to the editor.
    fn panel_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(r) = &self.results else { return };
        let len = r.run.rows.len();
        let at = r.selected;
        let to = match event.keystroke.key.as_str() {
            "up" => at.map_or(0, |i| i.saturating_sub(1)),
            "down" => at.map_or(0, |i| (i + 1).min(len.saturating_sub(1))),
            "enter" => at.unwrap_or(0),
            "escape" => {
                self.focus_editor = true;
                cx.notify();
                cx.stop_propagation();
                return;
            }
            _ => return,
        };
        if len > 0 {
            if let Some(r) = &self.results {
                r.scroll.scroll_to_item(to, ScrollStrategy::Nearest);
            }
            self.open_panel_row(to, cx);
            // The panel keeps the keyboard, to go on through the results.
            if let Some(r) = &self.results {
                window.focus(&r.focus, cx);
            }
            self.focus_editor = false;
        }
        cx.stop_propagation();
    }

    pub(super) fn close_panel(&mut self, cx: &mut Context<Self>) {
        self.results = None;
        self.focus_editor = true;
        cx.notify();
    }

    /// Drags the panel's top edge: the panel grows as it goes up.
    pub(super) fn drag_panel(&mut self, y: f32, window: &Window, cx: &mut Context<Self>) {
        let Some((y0, h0)) = self.panel_resizing else { return };
        let room = f32::from(window.viewport_size().height) - 220.0;
        self.panel_height = (h0 + y0 - y).clamp(PANEL_MIN, room.max(PANEL_MIN));
        cx.notify();
    }

    pub(super) fn default_panel_height() -> f32 {
        PANEL_HEIGHT
    }

    /// Shows the lines around the selected match, read from its open
    /// editor (with unsaved edits), the file last read, the disk, or the
    /// workspace; coloured off the UI thread.
    fn update_preview(&mut self, cx: &mut Context<Self>) {
        let Some(p) = &mut self.find else { return };
        let want = match p.items.get(p.selected) {
            Some(Item::Hit(f, h)) => p.text.as_ref().and_then(|r| r.hit(*f, *h)),
            Some(Item::File(f)) => p.text.as_ref().and_then(|r| r.hit(*f, 0)),
            _ => None,
        };
        let Some((rel, hit)) = want else {
            p.preview = None;
            p.preview_for = None;
            p.preview_task = None;
            return;
        };
        if p.preview_for.as_ref() == Some(&(rel.clone(), hit.line)) {
            return;
        }
        p.preview_for = Some((rel.clone(), hit.line));
        let path = self.root.join(&rel);
        let first = hit.line.saturating_sub(AROUND);
        let editor = self.open.iter().find(|f| f.path == path).and_then(OpenFile::view).map(|v| {
            let b = &v.read(cx).buffer;
            (first..(first + 2 * AROUND + 1).min(b.len_lines())).map(|i| b.line(i)).collect::<Vec<String>>()
        });
        let p = self.find.as_mut().unwrap();
        let cached = p.preview_file.as_ref().filter(|(r, _)| *r == rel).map(|(_, t)| t.clone());
        let read = match (&editor, &cached) {
            (None, None) => self.remote_read_text(&path),
            _ => None,
        };
        let local = self.remote.is_none();
        let lang = shed_project::detect(&path);
        let palette = self.settings.palette.clone();
        let task = cx.spawn(async move |this, cx| {
            let (lines, text) = match editor {
                Some(lines) => (lines, None),
                None => {
                    let text = match (cached, read) {
                        (Some(t), _) => Some(t),
                        (None, Some(read)) => read.await.map(Arc::new),
                        (None, None) if local => cx.background_executor().spawn(async move { read_capped(&path) }).await.map(Arc::new),
                        _ => None,
                    };
                    let Some(text) = text else { return };
                    (text.lines().skip(first).take(2 * AROUND + 1).map(str::to_string).collect(), Some(text))
                }
            };
            let made = cx.background_executor().spawn(async move { make_preview(rel, &hit, first, lines, lang, &palette) }).await;
            this.update(cx, |this, cx| {
                let Some(p) = &mut this.find else { return };
                if p.preview_for.as_ref() != Some(&(made.rel.clone(), made.line)) {
                    return;
                }
                if let Some(text) = text {
                    p.preview_file = Some((made.rel.clone(), text));
                }
                p.preview = Some(made);
                cx.notify();
            })
            .ok();
        });
        self.find.as_mut().unwrap().preview_task = Some(task);
    }

    // ------------------------------------------------------------ drawing

    fn option_toggle(&self, id: &'static str, label: &'static str, on: bool, tip: &'static str, ui: &UiColors) -> Stateful<gpui::Div> {
        div()
            .id(id)
            .px_1()
            .rounded_sm()
            .cursor_pointer()
            .text_size(px(11.0 * self.z()))
            .text_color(hsla(if on { ui.text } else { ui.text_dim }))
            .when(on, |d| d.bg(hsla_alpha(self.accent, 0.3)))
            .hover(|s| s.bg(hsla(ui.tab_hover)))
            .tooltip(menu::tooltip(tip))
            .child(label)
    }

    fn button(&self, id: &'static str, glyph: &'static str, label: &'static str, ui: &UiColors) -> Stateful<gpui::Div> {
        div()
            .id(id)
            .flex()
            .flex_none()
            .items_center()
            .gap_1()
            .px_1p5()
            .rounded_sm()
            .border_1()
            .border_color(hsla(ui.divider))
            .cursor_pointer()
            .text_size(px(11.0 * self.z()))
            .text_color(hsla(ui.text_dim))
            .hover(|s| s.bg(hsla(ui.tab_hover)).text_color(hsla(ui.text)))
            .child(svg().path(icon(glyph)).size(px(11.0 * self.z())).text_color(hsla(ui.text_dim)))
            .child(label)
    }

    /// A line of a text search's results: a file (its name, folder and
    /// number of lines), or one of its lines.
    fn result_row(&self, id: (&'static str, usize), found: &FileHits, hit: Option<usize>, selected: bool, ui: &UiColors) -> Stateful<gpui::Div> {
        let row = div()
            .id(id)
            .h(px(ROW_HEIGHT * self.z()))
            .flex()
            .flex_none()
            .items_center()
            .gap_1p5()
            .px_1()
            .rounded_sm()
            .cursor_pointer()
            .when(selected, |d| d.bg(hsla_alpha(self.accent, 0.25)))
            .when(!selected, |d| d.hover(|s| s.bg(hsla(ui.tab_hover))));
        match hit {
            None => {
                let name = found.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                let dir = found.path.parent().map(|p| p.display().to_string()).unwrap_or_default();
                row.child(svg().path(icon("file")).size(px(13.0)).flex_none().text_color(hsla(ui.text_dim)))
                    .child(div().flex_none().text_color(hsla(ui.text)).child(name))
                    .child(div().flex_1().min_w_0().truncate().text_color(hsla(ui.text_dim)).child(dir))
                    .child(div().flex_none().text_color(hsla(ui.text_dim)).child(found.hits.len().to_string()))
            }
            Some(h) => {
                let hit = &found.hits[h];
                // Without the line's leading blanks.
                let lead = hit.text.len() - hit.text.trim_start().len();
                let text = hit.text[lead..].to_string();
                let highlights: Vec<_> = hit
                    .ranges
                    .iter()
                    .filter(|r| r.start >= lead)
                    .map(|r| (r.start - lead..r.end - lead, HighlightStyle { background_color: Some(hsla_alpha(self.accent, 0.35)), ..Default::default() }))
                    .collect();
                row.pl(px(20.0))
                    .child(div().flex_none().w(px(40.0)).text_color(hsla(ui.text_dim)).child((hit.line + 1).to_string()))
                    .child(div().flex_1().min_w_0().truncate().text_color(hsla(ui.text)).child(StyledText::new(text).with_highlights(highlights)))
            }
        }
    }

    fn render_popup_rows(&mut self, range: Range<usize>, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let ui = current_ui(cx);
        let Some(p) = &self.find else { return Vec::new() };
        let accent = self.accent;
        let z = self.z();
        range
            .filter_map(|i| {
                let item = *p.items.get(i)?;
                let selected = i == p.selected;
                let select = cx.listener(move |this, e: &ClickEvent, _, cx| {
                    this.select_item(i, cx);
                    if e.click_count() >= 2 {
                        this.open_selected(cx);
                    }
                });
                Some(match item {
                    Item::Section(scope) => div()
                        .h(px(ROW_HEIGHT * z))
                        .flex()
                        .items_end()
                        .px_1()
                        .pb_0p5()
                        .text_size(px(11.0 * z))
                        .text_color(hsla(ui.text_dim))
                        .child(if scope == Scope::Names { "File names" } else { "Text in files" })
                        .into_any_element(),
                    Item::Name(n) => {
                        let (rel, matched) = p.names.get(n)?;
                        let path = rel.display().to_string();
                        let highlights: Vec<(Range<usize>, HighlightStyle)> = path
                            .char_indices()
                            .enumerate()
                            .filter(|(ci, _)| matched.binary_search(&(*ci as u32)).is_ok())
                            .map(|(_, (b, c))| (b..b + c.len_utf8(), HighlightStyle { color: Some(hsla(ui.ink(accent))), ..Default::default() }))
                            .collect();
                        div()
                            .id(("find-name", i))
                            .h(px(ROW_HEIGHT * z))
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .px_1()
                            .rounded_sm()
                            .cursor_pointer()
                            .text_color(hsla(ui.text))
                            .when(selected, |d| d.bg(hsla_alpha(accent, 0.25)))
                            .when(!selected, |d| d.hover(|s| s.bg(hsla(ui.tab_hover))))
                            .child(svg().path(icon("file")).size(px(13.0)).flex_none().text_color(hsla(ui.text_dim)))
                            .child(div().flex_1().min_w_0().truncate().child(StyledText::new(path).with_highlights(highlights)))
                            .on_click(select)
                            .into_any_element()
                    }
                    Item::File(f) | Item::Hit(f, _) => {
                        let found = p.text.as_ref()?.results.get(f)?;
                        let hit = if let Item::Hit(_, h) = item { Some(h) } else { None };
                        self.result_row(("find-hit", i), found, hit, selected, &ui).on_click(select).into_any_element()
                    }
                })
            })
            .collect()
    }

    /// The chosen line and those around it, under the list: as tall as
    /// they can be whenever text is searched, so the list keeps its place.
    fn render_preview(&self, p: &Popup, ui: &UiColors) -> Option<AnyElement> {
        if !p.scope.text() {
            return None;
        }
        let z = self.z();
        let height = px(18.0 * z * (2 * AROUND + 1) as f32 + 20.0 * z + 10.0);
        let frame = div().flex().flex_col().flex_none().h(height).overflow_hidden().border_t_1().border_color(hsla(ui.divider)).bg(hsla(ui.background)).py_1();
        let Some(pv) = p.preview.as_ref() else { return Some(frame.into_any_element()) };
        let mono = self.settings.font.family.clone();
        let line_h = px(18.0 * z);
        let mark = hsla_alpha(self.accent, 0.35);
        let lines = pv.lines.iter().enumerate().map(|(i, (text, colours))| {
            let n = pv.first + i;
            let at = n == pv.line;
            let marks: &[Range<usize>] = if at { &pv.marks } else { &[] };
            div()
                .h(line_h)
                .flex()
                .flex_none()
                .items_center()
                .when(at, |d| d.bg(hsla_alpha(self.accent, 0.08)))
                .child(div().flex_none().w(px(48.0)).pr_2().flex().justify_end().text_color(hsla(ui.text_dim)).child((n + 1).to_string()))
                .child(div().flex_1().min_w_0().whitespace_nowrap().overflow_hidden().text_color(hsla(ui.text)).child(StyledText::new(text.clone()).with_highlights(merged(colours, marks, text.len(), mark))))
        });
        Some(
            frame
                .child(
                    div()
                        .flex_none()
                        .h(px(20.0 * z))
                        .px_2()
                        .text_size(px(11.0 * z))
                        .text_color(hsla(ui.text_dim))
                        .truncate()
                        .child(format!("{}:{}", pv.rel.display(), pv.line + 1)),
                )
                .child(div().flex_none().font_family(mono).text_size(px(12.0 * z)).flex().flex_col().children(lines))
                .into_any_element(),
        )
    }

    /// The popup, centred over the tab. Around it nothing is drawn: a
    /// click there closes it.
    pub(super) fn render_popup(&self, ui: &UiColors, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = self.find.as_ref().filter(|p| p.shown)?;
        let z = self.z();
        let accent = self.accent;
        let mac = cfg!(target_os = "macos");
        let segment = |id: &'static str, glyph: &'static str, label: &'static str, scope: Scope, tip: &'static str| {
            let on = p.scope == scope;
            div()
                .id(id)
                .flex()
                .items_center()
                .gap_1()
                .px_2()
                .py_0p5()
                .cursor_pointer()
                .text_color(hsla(if on { ui.text } else { ui.text_dim }))
                .when(on, |d| d.bg(hsla_alpha(accent, 0.25)))
                .hover(|s| s.bg(hsla(ui.tab_hover)).text_color(hsla(ui.text)))
                .tooltip(menu::tooltip(tip))
                .child(svg().path(icon(glyph)).size(px(12.0 * z)).text_color(hsla(if on { ui.text } else { ui.text_dim })))
                .child(label)
                .on_click(cx.listener(move |this, _, _, cx| this.set_scope(scope, cx)))
        };
        let scopes = div()
            .flex()
            .flex_none()
            .rounded_sm()
            .overflow_hidden()
            .border_1()
            .border_color(hsla(ui.divider))
            .text_size(px(12.0 * z))
            .child(segment("scope-text", "search", "Text", Scope::Text, "Search the files' text (Tab switches)"))
            .child(segment("scope-names", "file", "File Names", Scope::Names, if mac { "Search the files' names, as Cmd+P does (Tab switches)" } else { "Search the files' names, as Ctrl+P does (Tab switches)" }))
            .child(segment("scope-both", "project", "Both", Scope::Both, "Names first, then text (Tab switches; Shift twice opens it)"));
        let status = match (p.scope, &p.text) {
            (Scope::Names, _) if self.remote.is_some() => format!("{} files", p.names.len()),
            (Scope::Names, _) => format!("{} of {} files", p.names.len(), self.files.len()),
            (_, Some(run)) => run.status(),
            _ => String::new(),
        };
        let error = p.text.as_ref().is_some_and(|r| r.error.is_some());
        let can_panel = p.text.as_ref().is_some_and(|r| !r.query.text.is_empty() && r.error.is_none());
        let header = div()
            .flex()
            .flex_none()
            .items_center()
            .gap_2()
            .child(scopes)
            .child(div().flex_1().min_w_0().truncate().text_size(px(11.0 * z)).text_color(hsla(if error { ui.danger } else { ui.text_dim })).child(status))
            .when(can_panel, |d| {
                d.child(
                    self.button("open-in-panel", "split-down", "Open in Panel", ui)
                        .tooltip(menu::tooltip(if mac { "Show these results in a panel under the editor, to go through them (Cmd+Enter)" } else { "Show these results in a panel under the editor, to go through them (Ctrl+Enter)" }))
                        .on_click(cx.listener(|this, _, _, cx| this.open_in_panel(cx))),
                )
            })
            .child(
                div()
                    .id("find-close")
                    .flex_none()
                    .p_1()
                    .rounded_sm()
                    .cursor_pointer()
                    .hover(|s| s.bg(hsla(ui.tab_hover)))
                    .tooltip(menu::tooltip("Close (Escape)"))
                    .on_click(cx.listener(|this, _, _, cx| this.close_popup(cx)))
                    .child(svg().path(icon("close")).size(px(11.0)).text_color(hsla(ui.text_dim))),
            );
        let field = |editor: &Entity<LineEditor>| {
            let handle = editor.read(cx).focus_handle(cx);
            div().flex_1().min_w_0().on_mouse_down(MouseButton::Left, move |_, window, cx| window.focus(&handle, cx)).child(editor.clone())
        };
        let query_row = div()
            .flex()
            .flex_none()
            .items_center()
            .gap_1()
            .text_size(px(13.0 * z))
            .child(svg().path(icon("search")).size(px(14.0)).flex_none().text_color(hsla(ui.text_dim)))
            .child(field(&p.query))
            .when(p.scope.text(), |d| {
                d.child(self.option_toggle("find-case", "Aa", p.case_sensitive, "Match case (Alt+C)", ui).on_click(cx.listener(|this, _, _, cx| this.toggle_popup_option(0, cx))))
                    .child(self.option_toggle("find-word", "W", p.whole_word, "Whole words (Alt+W)", ui).on_click(cx.listener(|this, _, _, cx| this.toggle_popup_option(1, cx))))
                    .child(self.option_toggle("find-regex", ".*", p.regex, "Regular expression (Alt+R)", ui).on_click(cx.listener(|this, _, _, cx| this.toggle_popup_option(2, cx))))
            });
        let replace_row = (p.scope == Scope::Text).then(|| {
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap_1()
                .text_size(px(13.0 * z))
                .child(div().flex_none().w(px(14.0)).text_size(px(11.0 * z)).text_color(hsla(ui.text_dim)).child("→"))
                .child(field(&p.replace))
                .child(
                    self.button("replace-all", "pencil", "Replace All…", ui)
                        .tooltip(menu::tooltip(if mac { "Replace every match in every file found, after asking; files with unsaved changes are skipped (Cmd+H goes to the field)" } else { "Replace every match in every file found, after asking; files with unsaved changes are skipped (Ctrl+H goes to the field)" }))
                        .on_click(cx.listener(|this, _, window, cx| this.replace_all(window, cx))),
                )
        });
        let list = uniform_list("find-results", p.items.len(), cx.processor(|this, range, _, cx| this.render_popup_rows(range, cx)))
            .track_scroll(&p.scroll)
            .flex_1()
            .min_h_0();
        let list = crate::scrollbar::with_bar(list, crate::scrollbar::Source::uniform(&p.scroll), &self.bars.search, ui).flex_1().min_h_0();
        let empty = p.items.is_empty().then(|| {
            let text = p.query.read(cx).text();
            let say = match p.scope {
                _ if !text.is_empty() => "",
                Scope::Text => "Type to search every file's text",
                Scope::Names => "Type part of a file's name: pv finds project_view.rs",
                Scope::Both => "Type to search the files' names and text",
            };
            div().flex_none().px_1().py_2().text_size(px(12.0 * z)).text_color(hsla(ui.text_dim)).child(say)
        });
        let hint = if mac {
            "↑↓ choose · Enter opens · Tab: Text, File Names, Both · Cmd+Enter: in a panel · Esc closes"
        } else {
            "↑↓ choose · Enter opens · Tab: Text, File Names, Both · Ctrl+Enter: in a panel · Esc closes"
        };
        let dialog = div()
            .id("search-popup")
            .w(relative(0.78))
            .h(relative(0.78))
            .min_w(px(460.0))
            .min_h(px(260.0))
            .flex()
            .flex_col()
            .rounded_lg()
            .overflow_hidden()
            .bg(hsla(ui.tab_active))
            .border_1()
            .border_color(hsla(ui.divider))
            .text_size(px(13.0 * z))
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .capture_key_down(cx.listener(Self::popup_key))
            .child(div().flex().flex_col().flex_none().gap_1p5().px_3().pt_2().pb_1p5().child(header).child(query_row).children(replace_row))
            .child(div().flex_1().min_h_0().flex().flex_col().px_2().pb_1().border_t_1().border_color(hsla(ui.divider)).children(empty).child(list))
            .children(self.render_preview(p, ui))
            .child(div().flex_none().px_3().py_1().border_t_1().border_color(hsla(ui.divider)).text_size(px(11.0 * z)).text_color(hsla(ui.text_dim)).truncate().child(hint));
        Some(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .occlude()
                .on_mouse_down(MouseButton::Left, cx.listener(|this, _: &MouseDownEvent, _, cx| this.close_popup(cx)))
                .child(dialog)
                .into_any_element(),
        )
    }

    fn render_panel_rows(&mut self, range: Range<usize>, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let ui = current_ui(cx);
        let Some(r) = &self.results else { return Vec::new() };
        range
            .filter_map(|i| {
                let &(f, hit) = r.run.rows.get(i)?;
                let found = r.run.results.get(f)?;
                Some(
                    self.result_row(("panel-hit", i), found, hit, r.selected == Some(i), &ui)
                        .on_click(cx.listener(move |this, _, _, cx| this.open_panel_row(i, cx)))
                        .into_any_element(),
                )
            })
            .collect()
    }

    /// The results panel under the editor, with its edge to drag above it.
    pub(super) fn render_results(&self, ui: &UiColors, cx: &mut Context<Self>) -> Option<AnyElement> {
        let r = self.results.as_ref()?;
        let z = self.z();
        let run = &r.run;
        let q = &run.query;
        let edge = div()
            .id("results-edge")
            .flex_none()
            .h(px(5.0))
            .w_full()
            .flex()
            .flex_col()
            .justify_center()
            .cursor_row_resize()
            .on_mouse_down(MouseButton::Left, cx.listener(|this, e: &MouseDownEvent, _, cx| {
                this.panel_resizing = Some((f32::from(e.position.y), this.panel_height));
                cx.stop_propagation();
            }))
            .child(div().h(px(1.0)).w_full().bg(hsla(ui.divider)));
        let header = div()
            .flex()
            .flex_none()
            .items_center()
            .gap_1p5()
            .h(px(28.0 * z.max(1.0)))
            .px_2()
            .border_b_1()
            .border_color(hsla(ui.divider))
            .text_size(px(12.0 * z))
            .child(svg().path(icon("search")).size(px(13.0)).flex_none().text_color(hsla(ui.text_dim)))
            .child(div().flex_none().text_color(hsla(ui.text_dim)).child("Results for"))
            .child(div().flex_none().max_w(px(360.0)).truncate().text_color(hsla(ui.text)).child(format!("“{}”", q.text)))
            .child(self.option_toggle("panel-case", "Aa", q.case_sensitive, "Match case: search again with or without", ui).on_click(cx.listener(|this, _, _, cx| this.toggle_panel_option(0, cx))))
            .child(self.option_toggle("panel-word", "W", q.whole_word, "Whole words: search again with or without", ui).on_click(cx.listener(|this, _, _, cx| this.toggle_panel_option(1, cx))))
            .child(self.option_toggle("panel-regex", ".*", q.regex, "Regular expression: search again with or without", ui).on_click(cx.listener(|this, _, _, cx| this.toggle_panel_option(2, cx))))
            .child(div().flex_1().min_w_0().truncate().text_size(px(11.0 * z)).text_color(hsla(if run.error.is_some() { ui.danger } else { ui.text_dim })).child(run.status()))
            .child(self.button("results-refresh", "refresh", "Refresh", ui).tooltip(menu::tooltip("Search again: the files as they are now")).on_click(cx.listener(|this, _, _, cx| this.refresh_panel(cx))))
            .child(
                div()
                    .id("results-close")
                    .flex_none()
                    .p_1()
                    .rounded_sm()
                    .cursor_pointer()
                    .hover(|s| s.bg(hsla(ui.tab_hover)))
                    .tooltip(menu::tooltip("Close the results"))
                    .on_click(cx.listener(|this, _, _, cx| this.close_panel(cx)))
                    .child(svg().path(icon("close")).size(px(11.0)).text_color(hsla(ui.text_dim))),
            );
        let list = uniform_list("results-list", run.rows.len(), cx.processor(|this, range, _, cx| this.render_panel_rows(range, cx)))
            .track_scroll(&r.scroll)
            .flex_1()
            .min_h_0()
            .px_1();
        let list = crate::scrollbar::with_bar(list, crate::scrollbar::Source::uniform(&r.scroll), &self.bars.results, ui).flex_1().min_h_0();
        Some(
            div()
                .flex()
                .flex_col()
                .flex_none()
                .h(px(self.panel_height))
                .bg(hsla(ui.background))
                .child(edge)
                .child(
                    div()
                        .id("results-panel")
                        .flex_1()
                        .min_h_0()
                        .flex()
                        .flex_col()
                        .text_size(px(12.0 * z))
                        .track_focus(&r.focus)
                        .on_key_down(cx.listener(Self::panel_key))
                        .on_mouse_down(MouseButton::Left, cx.listener(|this, _, window, cx| {
                            if let Some(r) = &this.results {
                                window.focus(&r.focus, cx);
                            }
                        }))
                        .child(header)
                        .child(list),
                )
                .into_any_element(),
        )
    }
}

/// A file's text for a preview, unless it is too large or not text.
fn read_capped(path: &Path) -> Option<String> {
    if std::fs::metadata(path).ok()?.len() > MAX_OPEN {
        return None;
    }
    std::fs::read_to_string(path).ok()
}

/// The preview of a hit at `first + …`: its lines coloured as `lang`
/// (only these lines are parsed: cheap, and nearly always right), tabs as
/// four spaces, the matches marked.
fn make_preview(rel: PathBuf, hit: &Hit, first: usize, lines: Vec<String>, lang: Option<&'static shed_project::Lang>, palette: &shed_emu::Palette) -> Preview {
    let snippet = lines.join("\n");
    let spans = lang.and_then(|l| shed_project::highlight(l, &snippet));
    let mut marks = Vec::new();
    let lines = lines
        .into_iter()
        .enumerate()
        .map(|(i, line)| {
            let (shown, at) = untab(&line);
            let colours = spans
                .as_ref()
                .and_then(|s| s.get(i))
                .map(|s| s.iter().filter(|(r, _)| r.end <= line.len()).map(|(r, style)| (at[r.start]..at[r.end], syntax_color(*style, palette))).collect())
                .unwrap_or_default();
            if first + i == hit.line {
                marks = hit.ranges.iter().map(|r| (hit.offset + r.start, hit.offset + r.end)).filter(|(a, b)| *b <= line.len() && a < b).map(|(a, b)| at[a]..at[b]).collect();
            }
            (shown, colours)
        })
        .collect();
    Preview { rel, line: hit.line, first, lines, marks }
}

/// A line with its tabs as spaces (to stops of four), and where each of
/// its bytes went (one more for its end).
fn untab(line: &str) -> (String, Vec<usize>) {
    let mut out = String::with_capacity(line.len());
    let mut at = Vec::with_capacity(line.len() + 1);
    let mut col = 0;
    for (i, c) in line.char_indices() {
        at.resize(i, out.len());
        at.push(out.len());
        if c == '\t' {
            let n = 4 - col % 4;
            out.extend(std::iter::repeat_n(' ', n));
            col += n;
        } else {
            out.push(c);
            col += 1;
        }
    }
    at.resize(line.len(), out.len());
    at.push(out.len());
    (out, at)
}

/// Colours and match marks as highlights that do not overlap.
fn merged(colours: &[(Range<usize>, Rgb)], marks: &[Range<usize>], len: usize, mark: gpui::Hsla) -> Vec<(Range<usize>, HighlightStyle)> {
    let mut cuts: Vec<usize> = colours.iter().flat_map(|(r, _)| [r.start, r.end]).chain(marks.iter().flat_map(|r| [r.start, r.end])).filter(|c| *c <= len).collect();
    cuts.sort_unstable();
    cuts.dedup();
    cuts.windows(2)
        .filter_map(|w| {
            let piece = w[0]..w[1];
            let color = colours.iter().find(|(r, _)| r.start <= piece.start && piece.end <= r.end).map(|(_, c)| hsla(*c));
            let marked = marks.iter().any(|r| r.start <= piece.start && piece.end <= r.end);
            (color.is_some() || marked).then(|| (piece, HighlightStyle { color, background_color: marked.then_some(mark), ..Default::default() }))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_quick_taps_of_shift_alone() {
        let t0 = Instant::now();
        let ms = |n| t0 + Duration::from_millis(n);
        let (shift, none) = (Modifiers::shift(), Modifiers::default());
        let mut taps = ShiftTaps::default();
        assert!(!taps.modifiers(shift, ms(0)));
        assert!(!taps.modifiers(none, ms(80)));
        assert!(!taps.modifiers(shift, ms(200)));
        assert!(taps.modifiers(none, ms(260)), "the second tap");
        // A third tap starts over.
        assert!(!taps.modifiers(shift, ms(300)));
        assert!(!taps.modifiers(none, ms(350)));
        // Too slow between them.
        let mut taps = ShiftTaps::default();
        taps.modifiers(shift, ms(0));
        taps.modifiers(none, ms(80));
        taps.modifiers(shift, ms(500));
        assert!(!taps.modifiers(none, ms(560)));
        // Held, as for typing capitals: no tap.
        let mut taps = ShiftTaps::default();
        taps.modifiers(shift, ms(0));
        taps.modifiers(none, ms(700));
        taps.modifiers(shift, ms(750));
        assert!(!taps.modifiers(none, ms(800)));
        // A letter typed with Shift between them.
        let mut taps = ShiftTaps::default();
        taps.modifiers(shift, ms(0));
        taps.modifiers(none, ms(60));
        taps.modifiers(shift, ms(120));
        taps.other();
        assert!(!taps.modifiers(none, ms(180)));
        // Part of a shortcut: Ctrl+Shift.
        let mut taps = ShiftTaps::default();
        taps.modifiers(shift, ms(0));
        taps.modifiers(none, ms(60));
        taps.modifiers(shift, ms(120));
        taps.modifiers(Modifiers { shift: true, control: true, ..Default::default() }, ms(140));
        taps.modifiers(shift, ms(160));
        assert!(!taps.modifiers(none, ms(200)));
    }

    #[test]
    fn previews_show_tabs_as_spaces_and_mark_the_match() {
        let (s, at) = untab("\tlet a = b;");
        assert_eq!(s, "    let a = b;");
        assert_eq!(at[1], 4);
        assert_eq!(at[11], 14);
        let hit = Hit { line: 1, text: "\tlet a = b;".into(), ranges: vec![Range { start: 5, end: 6 }], offset: 0 };
        let p = make_preview("a.rs".into(), &hit, 0, vec!["fn f() {".into(), "\tlet a = b;".into(), "}".into()], shed_project::detect(Path::new("a.rs")), &shed_emu::Palette::default());
        assert_eq!(p.marks, vec![8..9]);
        assert_eq!(&p.lines[1].0[8..9], "a");
        assert!(!p.lines[0].1.is_empty(), "coloured as Rust");
        let pieces = merged(&[(0..3, Rgb::hex(0x112233))], &[Range { start: 2, end: 5 }], 6, gpui::Hsla::default());
        assert_eq!(pieces.iter().map(|(r, _)| r.clone()).collect::<Vec<_>>(), vec![0..2, 2..3, 3..5]);
    }
}

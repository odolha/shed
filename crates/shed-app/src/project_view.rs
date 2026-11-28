//! A project tab: a folder of code. A header names the folder; on the left,
//! its files as a tree; on the right, the files open in it, each in an
//! editor. Everything follows the disk: files changed by the AI, Git or a
//! build show at once, in the tree and in the editor.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use gpui::{
    ClipboardItem, Context, Entity, FocusHandle, Focusable, HighlightStyle, KeyDownEvent, MouseButton, MouseDownEvent,
    MouseMoveEvent, PromptLevel, ScrollStrategy, SharedString, StyledText, Subscription, Task, UniformListScrollHandle,
    Window, div, prelude::*, px, svg, uniform_list,
};
use shed_model::{BenchId, Project, Rgb, TabId};
use shed_project::search::{FileHits, Query};
use shed_project::{Excluder, Lang, Style, Watch};
use shed_proto::ClientMsg;

use crate::assets::icon;
use shed_client::keeper_conn::KeeperConn;

#[path = "project_git.rs"]
mod git;
use git::{DiffSource, GitState};
#[path = "project_remote.rs"]
mod remote;
use remote::Remote;
use shed_client::nexus_api::RemoteWorkspace;
use crate::line_editor::LineEditor;
use crate::md_view::{MarkdownView, MdEvent};
use crate::menu::{self, Menu, MenuEntry, MenuHost};
use crate::settings::Settings;
use crate::text_view::{LineSpans, TextEvent, TextOptions, TextView};
use crate::theme::{UiColors, current_ui, hsla, hsla_alpha};

const ROW_HEIGHT: f32 = 24.0;
const INDENT: f32 = 14.0;
const TREE_WIDTH: f32 = 280.0;
/// Search stops after this many matching lines.
const SEARCH_LIMIT: usize = 5000;
/// Files this big open as a note, not in the editor.
const MAX_OPEN: u64 = 8 * 1024 * 1024;
/// Files this big are not coloured.
const MAX_HIGHLIGHT: usize = 1024 * 1024;
/// The project tab's scrollbars (their state across frames).
#[derive(Default)]
pub struct Bars {
    pub tree: crate::scrollbar::State,
    pub search: crate::scrollbar::State,
    pub git_files: crate::scrollbar::State,
    pub git_files_scroll: gpui::ScrollHandle,
    pub history: crate::scrollbar::State,
    pub diff: crate::scrollbar::State,
}

/// How long a changed file keeps its mark in the tree.
const RECENT: Duration = Duration::from_secs(5 * 60);
/// Colouring waits for typing to pause this long.
const HIGHLIGHT_DELAY: Duration = Duration::from_millis(60);
/// Unsaved edits are written aside this long after the last keystroke.
const RECOVERY_DELAY: Duration = Duration::from_millis(1500);

/// A line of the file tree.
struct Row {
    path: PathBuf,
    name: SharedString,
    depth: usize,
    dir: bool,
    hidden: bool,
}

enum Content {
    Text(Entity<TextView>),
    /// Two versions of a file compared (Git).
    Diff(Box<git::DiffView>),
    /// A picture, at a zoom; `None` when it could not be read.
    Picture(Option<crate::picture::Picture>, crate::picture::Zoom),
    Binary,
    TooLarge(u64),
    /// Being read (from another workspace).
    Loading,
    /// Could not be read, saying why.
    Unreadable(String),
}

/// How a file open in the editor stands against the disk.
#[derive(Clone, Copy, PartialEq)]
enum Disk {
    Same,
    /// Changed on disk while it had unsaved edits here.
    Changed,
    Deleted,
}

/// A Markdown file drawn as a document, and whether that shows (View) or
/// its editor does (Edit): one at a time.
struct MdMode {
    view: Entity<MarkdownView>,
    viewing: bool,
    _sub: Subscription,
}

struct OpenFile {
    path: PathBuf,
    content: Content,
    /// A Markdown file's View (with the editor's text).
    md: Option<MdMode>,
    lang: Option<&'static Lang>,
    disk: Disk,
    /// Unsaved edits were brought back from a recovery file.
    restored: bool,
    highlight: Option<Task<()>>,
    recovery: Option<Task<()>>,
    _sub: Option<Subscription>,
}

impl OpenFile {
    fn view(&self) -> Option<&Entity<TextView>> {
        match &self.content {
            Content::Text(v) => Some(v),
            _ => None,
        }
    }

    /// The Markdown View, while it shows instead of the editor.
    fn viewing(&self) -> Option<&Entity<MarkdownView>> {
        self.md.as_ref().filter(|m| m.viewing).map(|m| &m.view)
    }

    fn name(&self) -> String {
        self.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
    }
}

/// What the left panel shows.
#[derive(Clone, Copy, PartialEq)]
enum Panel {
    Files,
    Search,
    Changes,
    History,
}

/// Search in files (Ctrl+Shift+F).
struct SearchPanel {
    query: Entity<LineEditor>,
    replace: Entity<LineEditor>,
    regex: bool,
    case_sensitive: bool,
    whole_word: bool,
    /// Files with matches, by path.
    results: Vec<FileHits>,
    /// What the list shows: a file, or one of its hits.
    rows: Vec<(usize, Option<usize>)>,
    /// What `results` are for.
    searched: Option<Query>,
    cancel: Arc<AtomicBool>,
    running: bool,
    error: Option<String>,
    task: Option<Task<()>>,
    scroll: UniformListScrollHandle,
    _subs: Vec<Subscription>,
}

impl SearchPanel {
    fn query(&self, cx: &gpui::App) -> Query {
        Query {
            text: self.query.read(cx).text().to_string(),
            regex: self.regex,
            case_sensitive: self.case_sensitive,
            whole_word: self.whole_word,
        }
    }

    fn rebuild_rows(&mut self) {
        self.rows = self.results.iter().enumerate().flat_map(|(f, r)| std::iter::once((f, None)).chain((0..r.hits.len()).map(move |h| (f, Some(h))))).collect();
    }
}

/// Open by name (Ctrl+P).
struct QuickOpen {
    editor: Entity<LineEditor>,
    /// Paths (relative to the root), with the matched chars of each.
    results: Vec<(PathBuf, Vec<u32>)>,
    selected: usize,
    /// Asking another workspace for them.
    task: Option<Task<()>>,
    _sub: Subscription,
}

pub struct ProjectView {
    pub bench: BenchId,
    pub tab: TabId,
    pub root: PathBuf,
    pub accent: Rgb,
    exclude: Vec<String>,
    conn: KeeperConn,
    /// The settings with the tab's zoom in the font size (`base` without).
    settings: Settings,
    base: Settings,
    zoom: f32,
    rows: Vec<Row>,
    /// Open folders, kept as the tree is rebuilt.
    expanded: HashSet<PathBuf>,
    selected: Option<PathBuf>,
    tree_focus: FocusHandle,
    scroll: UniformListScrollHandle,
    /// Every file not ignored, relative to the root, sorted.
    files: Arc<Vec<PathBuf>>,
    walking: Option<Task<()>>,
    watch: Option<Watch>,
    /// Folders could not all be watched; the tree catches up on Refresh.
    limited: bool,
    /// Paths changed lately, for their mark in the tree.
    recent: HashMap<PathBuf, Instant>,
    open: Vec<OpenFile>,
    active: Option<usize>,
    quick: Option<QuickOpen>,
    menu: Option<Menu<Self>>,
    notice: Option<String>,
    /// Give the active editor the keyboard at the next render.
    focus_editor: bool,
    panel: Panel,
    search: Option<SearchPanel>,
    tree_width: f32,
    /// The left panel's edge being dragged: where the mouse and the width started.
    resizing: Option<(f32, f32)>,
    /// The repository the folder is in, if any, and its state.
    git: Option<GitState>,
    /// The scrollbars of the tree and the lists.
    bars: Bars,
    /// The field for a new link (the bench's), while open.
    new_link: Option<(Entity<LineEditor>, Subscription)>,
    /// The field naming a new file (or folder, `true`) in a folder, while open.
    new_entry: Option<(PathBuf, bool, Entity<LineEditor>, Subscription)>,
    /// The status bar shows who last changed the cursor's line.
    blame_on: bool,
    /// Blame for a file, while it matches the file shown.
    blame: Option<(PathBuf, Vec<shed_git::BlameLine>)>,
    blame_task: Option<(PathBuf, Task<()>)>,
    /// A conflicted file shown three ways: our version and theirs beside it.
    merge_sides: Option<(PathBuf, Entity<TextView>, Entity<TextView>)>,
    /// Another workspace's project: read through the nexus, not the disk.
    remote: Option<Remote>,
}

impl ProjectView {
    /// A project tab's view: of a folder on this machine, or (`remote`)
    /// on another workspace, read through the nexus.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        bench: BenchId,
        tab: TabId,
        project: &Project,
        accent: Rgb,
        conn: KeeperConn,
        settings: Settings,
        remote: Option<RemoteWorkspace>,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut view = Self {
            bench,
            tab,
            root: project.root.clone(),
            accent,
            exclude: project.exclude.clone(),
            conn,
            base: settings.clone(),
            settings,
            zoom: 0.0,
            rows: Vec::new(),
            expanded: HashSet::new(),
            selected: None,
            tree_focus: cx.focus_handle(),
            scroll: UniformListScrollHandle::new(),
            files: Arc::default(),
            walking: None,
            watch: None,
            limited: false,
            recent: HashMap::new(),
            open: Vec::new(),
            active: None,
            quick: None,
            menu: None,
            notice: None,
            focus_editor: false,
            panel: Panel::Files,
            search: None,
            tree_width: TREE_WIDTH,
            resizing: None,
            git: None,
            new_link: None,
            new_entry: None,
            bars: Bars::default(),
            blame_on: false,
            blame: None,
            blame_task: None,
            merge_sides: None,
            remote: remote.map(|ws| Remote::new(ws, crate::workspace_api::tab(tab))),
        };
        view.rebuild();
        view.start_walk(cx);
        let settings = view.settings.clone();
        // Another workspace's repository is known once its status comes.
        if view.remote.is_none() {
            view.git = GitState::new(&view.root, &settings, cx);
        }
        view.git_refresh(cx);
        view.start_fetching(cx);
        for path in &project.open {
            if view.remote.is_some() || path.is_file() {
                view.open_file(path.clone(), None, false, cx);
            }
        }
        view.active = project.active.filter(|i| *i < view.open.len()).or((!view.open.is_empty()).then_some(0));
        view
    }

    /// Where the keyboard goes when the tab is shown: the open file, else the tree.
    pub fn focus_target(&self, cx: &gpui::App) -> FocusHandle {
        let file = self.active.and_then(|i| self.open.get(i));
        if let Some(md) = file.and_then(OpenFile::viewing) {
            return md.read(cx).focus_handle().clone();
        }
        match file.and_then(OpenFile::view) {
            Some(view) => view.read(cx).focus_handle().clone(),
            None => self.tree_focus.clone(),
        }
    }

    /// Takes new colours and font from a reloaded config.
    /// Wraps long lines in every open file (and remembers it, `[editor] wrap`).
    fn set_wrap(&mut self, wrap: bool, cx: &mut Context<Self>) {
        self.settings.config.editor.wrap = wrap;
        self.base.config.editor.wrap = wrap;
        for f in &self.open {
            if let Some(view) = f.view().cloned() {
                view.update(cx, |v, cx| v.set_wrap(wrap, cx));
            }
        }
        if let Some(state) = cx.try_global::<crate::state::AppHandle>().and_then(|h| h.0.upgrade()) {
            state.update(cx, |state, cx| state.set_config_value(Some("editor"), "wrap", wrap.into(), cx));
        }
        cx.notify();
    }

    pub fn apply(&mut self, settings: &Settings, cx: &mut Context<Self>) {
        self.base = settings.clone();
        self.settings = settings.zoomed(self.zoom);
        let settings = self.settings.clone();
        let wrap = settings.config.editor.wrap;
        for i in 0..self.open.len() {
            if let Some(view) = self.open[i].view().cloned() {
                view.update(cx, |v, cx| {
                    v.apply(&settings, cx);
                    v.set_wrap(wrap, cx);
                });
            }
            if let Some(md) = self.open[i].md.as_ref().map(|m| m.view.clone()) {
                md.update(cx, |m, cx| m.apply(&settings, cx));
            }
            self.rehighlight(i, cx);
        }
        if let Some((_, ours, theirs)) = self.merge_sides.clone() {
            for view in [ours, theirs] {
                view.update(cx, |v, cx| v.apply(&settings, cx));
            }
        }
        cx.notify();
    }

    /// The project's folder and its files (relative to it), as last listed.
    pub fn file_index(&self) -> (PathBuf, Arc<Vec<PathBuf>>) {
        (self.root.clone(), self.files.clone())
    }

    /// The tab's zoom, in font points: the code, the tree and the lists.
    pub fn set_zoom(&mut self, zoom: f32, cx: &mut Context<Self>) {
        if zoom != self.zoom {
            self.zoom = zoom;
            let base = self.base.clone();
            self.apply(&base, cx);
        }
    }

    /// How much larger than usual the tab's text is drawn.
    fn z(&self) -> f32 {
        // The tab's zoom and the configured size together.
        self.settings.font.size / crate::theme::BASE_FONT_SIZE
    }

    /// Follows the tab's project as the keeper has it: another folder, or
    /// other excludes. (Open files are this view's to change.)
    pub fn set_project(&mut self, project: &Project, cx: &mut Context<Self>) {
        if project.root != self.root {
            self.root = project.root.clone();
            if let Some(r) = &mut self.remote {
                r.forget_folders();
            }
            self.expanded.clear();
            self.selected = None;
            self.open.clear();
            self.active = None;
            self.rebuild();
            self.start_walk(cx);
        }
        if project.exclude != self.exclude {
            self.exclude = project.exclude.clone();
            self.start_walk(cx);
        }
    }

    /// Tells the keeper what is open, to be saved with the bench.
    fn publish(&self) {
        // Diffs are not kept with the bench; files are.
        let files: Vec<usize> = (0..self.open.len()).filter(|i| !matches!(self.open[*i].content, Content::Diff(_))).collect();
        let project = Project {
            root: self.root.clone(),
            open: files.iter().map(|i| self.open[*i].path.clone()).collect(),
            active: self.active.and_then(|a| files.iter().position(|i| *i == a)),
            exclude: self.exclude.clone(),
            // Links are the bench's.
            links: Vec::new(),
        };
        self.conn.send_msg(ClientMsg::SetProject { tab: self.tab, project });
    }

    /// Lists the project's files and starts watching its folders, away
    /// from the UI thread.
    fn start_walk(&mut self, cx: &mut Context<Self>) {
        if self.remote.is_some() {
            return self.remote_start(cx);
        }
        let (root, exclude) = (self.root.clone(), self.exclude.clone());
        self.watch = None;
        self.walking = Some(cx.spawn(async move |this, cx| {
            let (tx, rx) = async_channel::unbounded::<Vec<PathBuf>>();
            let walked = cx
                .background_executor()
                .spawn(async move {
                    let walked = shed_project::walk(&root, &exclude);
                    // Not in unit tests: the watcher's thread wakes this task
                    // from outside GPUI's test scheduler, which fails the test.
                    // (Dropping the sender just ends the loop below.)
                    let watch = (!cfg!(test)).then(|| {
                        let excluder = Excluder::new(&root, &exclude);
                        Watch::new(&walked.dirs, excluder, move |batch| {
                            let _ = tx.send_blocking(batch);
                        })
                    });
                    (walked, watch)
                })
                .await;
            let (walked, watch) = walked;
            let alive = this
                .update(cx, |this, cx| {
                    this.files = Arc::new(walked.files);
                    match watch {
                        Some(Ok(w)) => {
                            this.limited = w.limited;
                            this.watch = Some(w);
                        }
                        Some(Err(e)) => {
                            tracing::warn!("cannot watch {}: {e}", this.root.display());
                            this.limited = true;
                        }
                        None => {}
                    }
                    this.refresh_quick(cx);
                    cx.notify();
                })
                .is_ok();
            if !alive {
                return;
            }
            while let Ok(batch) = rx.recv().await {
                if this.update(cx, |this, cx| this.on_disk_change(batch, cx)).is_err() {
                    break;
                }
            }
        }));
    }

    /// Paths changed on disk: the file list, the tree and open files follow.
    fn on_disk_change(&mut self, batch: Vec<PathBuf>, cx: &mut Context<Self>) {
        // Any change (in `.git` too) may change what Git says.
        self.git_refresh(cx);
        let excluder = Excluder::new(&self.root, &self.exclude);
        let now = Instant::now();
        let mut files = (*self.files).clone();
        let mut tree_changed = false;
        for path in &batch {
            if excluder.excludes(path, path.is_dir()) {
                continue;
            }
            self.recent.insert(path.clone(), now);
            let Ok(rel) = path.strip_prefix(&self.root) else { continue };
            if path.is_file() {
                if let Err(at) = files.binary_search_by(|f| f.as_path().cmp(rel)) {
                    files.insert(at, rel.to_path_buf());
                }
            } else if !path.exists() {
                files.retain(|f| !f.starts_with(rel));
            }
            let parent = path.parent().unwrap_or(&self.root);
            if parent == self.root || self.expanded.contains(parent) {
                tree_changed = true;
            }
        }
        self.recent.retain(|_, at| at.elapsed() < RECENT);
        self.files = Arc::new(files);
        if tree_changed {
            self.rebuild();
        }
        for i in 0..self.open.len() {
            if batch.contains(&self.open[i].path) {
                self.follow_disk(i, cx);
            }
            // A picture a Markdown file shows.
            if let Some(md) = self.open[i].md.as_ref().map(|m| m.view.clone()) {
                md.update(cx, |m, cx| batch.iter().for_each(|p| m.file_changed(p, cx)));
            }
        }
        cx.notify();
    }

    /// An open file changed on disk: unedited, it reloads in place; with
    /// unsaved edits, it says so and waits.
    fn follow_disk(&mut self, i: usize, cx: &mut Context<Self>) {
        if self.remote.is_some() {
            return self.remote_follow(i, cx);
        }
        let path = self.open[i].path.clone();
        if let Content::Picture(p, _) = &mut self.open[i].content {
            *p = crate::picture::read(&path);
            self.open[i].disk = if path.exists() { Disk::Same } else { Disk::Deleted };
            return;
        }
        if self.open[i].view().is_none() {
            return;
        }
        let Ok(text) = std::fs::read_to_string(&path) else {
            if !path.exists() {
                self.open[i].disk = Disk::Deleted;
            }
            return;
        };
        self.follow_text(i, text, cx);
    }

    /// An open file's text as it is now on disk: unedited, it reloads in
    /// place; with unsaved edits, it says so and waits.
    fn follow_text(&mut self, i: usize, text: String, cx: &mut Context<Self>) {
        let Some(view) = self.open[i].view().cloned() else { return };
        let (dirty, same) = {
            let v = view.read(cx);
            (v.buffer.is_dirty(), v.buffer.text() == text)
        };
        if same {
            self.open[i].disk = Disk::Same;
            view.update(cx, |v, _| v.buffer.mark_saved());
        } else if dirty {
            self.open[i].disk = Disk::Changed;
        } else {
            self.open[i].disk = Disk::Same;
            view.update(cx, |v, cx| v.reload(&text, cx));
        }
    }

    fn rebuild(&mut self) {
        let mut rows = Vec::new();
        self.add_children(&self.root.clone(), 0, &mut rows);
        self.rows = rows;
    }

    fn add_children(&self, dir: &Path, depth: usize, rows: &mut Vec<Row>) {
        let folder = match &self.remote {
            None => read_folder(dir, depth),
            Some(r) => r.rows(dir, depth),
        };
        for row in folder {
            let open = row.dir && self.expanded.contains(&row.path);
            let path = row.path.clone();
            rows.push(row);
            if open {
                self.add_children(&path, depth + 1, rows);
            }
        }
    }

    /// Reads everything again: the tree, the file list, open files.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        match &mut self.remote {
            None => self.expanded.retain(|dir| dir.is_dir()),
            Some(r) => {
                r.forget_folders();
                // Following the workspace again, past any note about it.
                self.notice = None;
            }
        }
        self.rebuild();
        self.start_walk(cx);
        for i in 0..self.open.len() {
            self.follow_disk(i, cx);
        }
        cx.notify();
    }

    fn selected_index(&self) -> Option<usize> {
        let selected = self.selected.as_ref()?;
        self.rows.iter().position(|r| &r.path == selected)
    }

    fn select(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(row) = self.rows.get(index) {
            self.selected = Some(row.path.clone());
            self.scroll.scroll_to_item(index, ScrollStrategy::Nearest);
            cx.notify();
        }
    }

    fn toggle(&mut self, dir: &Path, cx: &mut Context<Self>) {
        if !self.expanded.remove(dir) {
            self.expanded.insert(dir.to_path_buf());
        }
        self.rebuild();
        cx.notify();
    }

    /// Shows a folder in Files: the folders down to it open, it open too
    /// and selected (a bookmark's).
    pub fn reveal_folder(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.panel = Panel::Files;
        if path != self.root {
            self.expanded.insert(path.clone());
        }
        self.reveal(&path, cx);
    }

    /// Adds a bookmark to the bench.
    fn bookmark(&self, bookmark: shed_model::Bookmark) {
        self.conn.send_msg(ClientMsg::AddBookmark { bench: self.bench, bookmark });
    }

    /// Opens the folders down to `path` and selects it in the tree.
    fn reveal(&mut self, path: &Path, cx: &mut Context<Self>) {
        for dir in path.ancestors().skip(1) {
            if dir == self.root || !dir.starts_with(&self.root) {
                break;
            }
            self.expanded.insert(dir.to_path_buf());
        }
        self.rebuild();
        self.selected = Some(path.to_path_buf());
        if let Some(i) = self.selected_index() {
            self.scroll.scroll_to_item(i, ScrollStrategy::Center);
        }
        cx.notify();
    }

    fn click_row(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(row) = self.rows.get(index) else { return };
        let (path, dir) = (row.path.clone(), row.dir);
        self.selected = Some(path.clone());
        if dir {
            self.toggle(&path, cx);
        } else {
            self.open_file(path, None, true, cx);
        }
        cx.notify();
    }

    fn tree_key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let m = &event.keystroke.modifiers;
        if m.control || m.alt || m.platform || m.function {
            return;
        }
        let current = self.selected_index();
        let row = current.and_then(|i| self.rows.get(i)).map(|r| (r.path.clone(), r.dir, r.depth));
        match event.keystroke.key.as_str() {
            "down" => self.select(current.map_or(0, |i| (i + 1).min(self.rows.len().saturating_sub(1))), cx),
            "up" => self.select(current.map_or(0, |i| i.saturating_sub(1)), cx),
            "home" => self.select(0, cx),
            "end" => self.select(self.rows.len().saturating_sub(1), cx),
            "enter" => match row {
                Some((path, true, _)) => self.toggle(&path, cx),
                Some((path, false, _)) => {
                    self.open_file(path, None, true, cx);
                }
                None => return,
            },
            "right" => match row {
                Some((path, true, _)) if !self.expanded.contains(&path) => self.toggle(&path, cx),
                Some((_, true, _)) => self.select(current.unwrap() + 1, cx),
                _ => return,
            },
            "left" => match row {
                Some((path, true, _)) if self.expanded.contains(&path) => self.toggle(&path, cx),
                Some((_, _, depth)) if depth > 0 => {
                    let i = current.unwrap();
                    if let Some(parent) = self.rows[..i].iter().rposition(|r| r.depth < depth) {
                        self.select(parent, cx);
                    }
                }
                _ => return,
            },
            _ => return,
        }
        cx.stop_propagation();
    }

    /// Keys anywhere in the tab: open by name, close the file.
    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let ks = &event.keystroke;
        let sec = ks.modifiers.secondary();
        match ks.key.as_str() {
            "p" if sec && !ks.modifiers.shift => self.open_quick(window, cx),
            "f" if sec && ks.modifiers.shift => self.open_search(window, cx),
            "a" if sec && ks.modifiers.shift => self.send_to_ai(None, cx),
            // A Markdown file: View or Edit.
            "v" if sec && ks.modifiers.shift && self.active.and_then(|i| self.open.get(i)).is_some_and(|f| f.md.is_some()) => {
                if let Some(i) = self.active {
                    self.toggle_md(i, cx);
                }
            }
            "w" if sec && !ks.modifiers.shift => {
                if let Some(i) = self.active {
                    self.close_file(i, window, cx);
                }
            }
            _ => return,
        }
        cx.stop_propagation();
    }

    /// Shows what changed in a file: its diff where Git can say, else the file.
    pub fn review(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let rel = self.git.as_ref().and_then(|g| path.strip_prefix(&g.session.repo.root).ok().map(|r| r.display().to_string()));
        match rel {
            Some(rel) => self.open_diff(rel, DiffSource::Unstaged, cx),
            None => self.open_path(path, None, cx),
        }
    }

    /// Opens a file, or shows it if open, without taking the keyboard: for
    /// following what the AI edits.
    pub fn show_quietly(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if self.remote.is_none() && !path.is_file() {
            return;
        }
        self.open_file(path.clone(), None, false, cx);
        self.reveal(&path, cx);
    }

    /// Opens a file (or shows it if open), at a line and column from 1.
    pub fn open_path(&mut self, path: PathBuf, at: Option<(usize, Option<usize>)>, cx: &mut Context<Self>) {
        self.open_file(path.clone(), at, true, cx);
        self.reveal(&path, cx);
    }

    /// Opens a file and shows where it is: the Files panel, its folders
    /// open down to it, it selected.
    pub fn go_to_file(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.show_path(path, None, true, cx);
    }

    /// `open_path`, and with `files` the Files panel shows it.
    pub fn show_path(&mut self, path: PathBuf, at: Option<(usize, Option<usize>)>, files: bool, cx: &mut Context<Self>) {
        if files {
            self.panel = Panel::Files;
        }
        self.open_path(path, at, cx);
    }

    fn open_file(&mut self, path: PathBuf, at: Option<(usize, Option<usize>)>, focus: bool, cx: &mut Context<Self>) -> usize {
        let i = match self.open.iter().position(|f| f.path == path && !matches!(f.content, Content::Diff(_))) {
            Some(i) => i,
            None => {
                let file = self.load(path, cx);
                self.open.push(file);
                let i = self.open.len() - 1;
                self.rehighlight(i, cx);
                i
            }
        };
        self.active = Some(i);
        // A place in it is shown in the editor.
        if at.is_some() {
            self.set_md_viewing(i, false, cx);
        }
        if let (Some((line, col)), Some(view)) = (at, self.open[i].view().cloned()) {
            view.update(cx, |v, cx| v.go_to(line.saturating_sub(1), col.unwrap_or(1).saturating_sub(1), cx));
        } else if matches!(self.open[i].content, Content::Loading) {
            // Being read from another workspace: placed once it is there.
            let at = at.map(|(line, col)| (line.saturating_sub(1), col.unwrap_or(1).saturating_sub(1)));
            let path = self.open[i].path.clone();
            self.remote_pending(&path, remote::Pending { at, select: None, focus });
        }
        self.focus_editor |= focus;
        self.publish();
        cx.notify();
        i
    }

    fn load(&mut self, path: PathBuf, cx: &mut Context<Self>) -> OpenFile {
        if self.remote.is_some() {
            return self.remote_load(path, cx);
        }
        let lang = shed_project::detect(&path);
        let mut file = OpenFile { path: path.clone(), content: Content::Binary, md: None, lang, disk: Disk::Same, restored: false, highlight: None, recovery: None, _sub: None };
        let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        if crate::picture::is_picture(&path) {
            file.content = Content::Picture(crate::picture::read(&path), crate::picture::Zoom::Fit);
            return file;
        }
        if size > MAX_OPEN {
            file.content = Content::TooLarge(size);
            return file;
        }
        let Ok(bytes) = std::fs::read(&path) else { return file };
        if bytes.iter().take(8000).any(|b| *b == 0) {
            return file;
        }
        let text = String::from_utf8_lossy(&bytes).into_owned();
        self.edit_text(&mut file, &text, cx);
        file
    }

    /// Puts a file's text in an editor: with unsaved edits from before
    /// brought back, following its changes and keys.
    fn edit_text(&mut self, file: &mut OpenFile, text: &str, cx: &mut Context<Self>) {
        let lang = file.lang;
        let options = TextOptions { line_numbers: true, wrap: self.settings.config.editor.wrap, comment: lang.and_then(|l| l.comment), bookmark: true, ..Default::default() };
        let settings = self.settings.clone();
        let view = cx.new(|cx| TextView::new(text, options, &settings, cx));
        // Unsaved edits from before (a crash, a closed bench) come back.
        if let Some(saved) = shed_project::recovery::read(&self.recovery_key(&file.path))
            && saved != text
        {
            view.update(cx, |v, _| {
                v.buffer.select_all();
                v.buffer.insert(&saved);
                v.buffer.set_cursor(0, false);
            });
            file.restored = true;
        }
        file._sub = Some(cx.subscribe(&view, move |this, view, event: &TextEvent, cx| {
            let Some(i) = this.open.iter().position(|f| f.view() == Some(&view)) else { return };
            match event {
                TextEvent::Changed => {
                    this.rehighlight(i, cx);
                    this.schedule_recovery(i, cx);
                    cx.notify();
                }
                TextEvent::Save => this.save(i, cx),
                TextEvent::ToggleWrap => {
                    let wrap = !this.settings.config.editor.wrap;
                    this.set_wrap(wrap, cx);
                }
                // The cursor's line.
                TextEvent::Bookmark => {
                    let buffer = &view.read(cx).buffer;
                    let line = buffer.line_of(buffer.selection().head) as u32 + 1;
                    let path = this.open[i].path.clone();
                    this.bookmark(shed_model::Bookmark::file(path, Some(line)));
                }
                TextEvent::Submit | TextEvent::Cancel => {}
            }
        }));
        // Markdown opens drawn (View); Ctrl+Shift+V or the status bar's
        // toggle shows its editor (Edit).
        if crate::md_view::is_markdown(&file.path) {
            let (path, accent, settings, local) = (file.path.clone(), self.accent, self.settings.clone(), self.remote.is_none());
            let editor = view.clone();
            let md = cx.new(|cx| MarkdownView::new(path, editor, accent, settings, local, cx));
            let sub = cx.subscribe(&md, |this, _, event: &MdEvent, cx| match event {
                MdEvent::OpenFile(path, anchor) => this.open_md_link(path.clone(), anchor.clone(), cx),
            });
            file.md = Some(MdMode { view: md, viewing: true, _sub: sub });
        }
        file.content = Content::Text(view);
    }

    /// Shows a Markdown file drawn (`true`) or in its editor.
    fn set_md_viewing(&mut self, i: usize, viewing: bool, cx: &mut Context<Self>) {
        if let Some(md) = self.open.get_mut(i).and_then(|f| f.md.as_mut())
            && md.viewing != viewing
        {
            md.viewing = viewing;
            self.focus_editor = true;
            cx.notify();
        }
    }

    fn toggle_md(&mut self, i: usize, cx: &mut Context<Self>) {
        if let Some(viewing) = self.open.get(i).and_then(|f| f.md.as_ref()).map(|m| m.viewing) {
            self.set_md_viewing(i, !viewing, cx);
        }
    }

    /// A link in a Markdown file's View to a file of the project: opened
    /// here (at the heading an anchor names), a folder shown in the tree.
    fn open_md_link(&mut self, path: PathBuf, anchor: Option<String>, cx: &mut Context<Self>) {
        if self.remote.is_none() && path.is_dir() {
            self.panel = Panel::Files;
            return self.reveal_folder(path, cx);
        }
        if self.remote.is_none() && !path.is_file() {
            self.notice = Some(format!("No such file: {}", path.strip_prefix(&self.root).unwrap_or(&path).display()));
            return cx.notify();
        }
        self.open_path(path.clone(), None, cx);
        if let Some(anchor) = anchor
            && let Some(md) = self.open.iter().find(|f| f.path == path).and_then(OpenFile::viewing).cloned()
        {
            md.update(cx, |m, cx| m.go_to_anchor(&anchor, cx));
        }
    }

    /// Where a file's unsaved edits are kept aside: by its path, or for
    /// another workspace's file under a key naming that workspace.
    fn recovery_key(&self, path: &Path) -> PathBuf {
        match &self.remote {
            None => path.to_path_buf(),
            Some(r) => remote::recovery_key(&r.ws.id, path),
        }
    }

    /// Colours an open file again, once typing pauses, off the UI thread.
    fn rehighlight(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some(file) = self.open.get_mut(i) else { return };
        let (Some(lang), Some(view)) = (file.lang, file.view().cloned()) else { return };
        let palette = self.settings.palette.clone();
        file.highlight = Some(cx.spawn(async move |_, cx| {
            cx.background_executor().timer(HIGHLIGHT_DELAY).await;
            let text = view.read_with(cx, |v, _| v.buffer.rope().to_string());
            if text.len() > MAX_HIGHLIGHT {
                return;
            }
            let spans = cx
                .background_executor()
                .spawn(async move {
                    let spans = shed_project::highlight(lang, &text)?;
                    let lines: Vec<LineSpans> = spans
                        .into_iter()
                        .map(|line| line.into_iter().map(|(r, s)| (r, syntax_color(s, &palette))).collect())
                        .collect();
                    Some(Arc::new(lines))
                })
                .await;
            if let Some(spans) = spans {
                view.update(cx, |v, cx| v.set_highlights(Some(spans), cx));
            }
        }));
    }

    /// Writes unsaved edits aside, so nothing is lost if Shed or the bench
    /// closes first; a clean file's recovery file goes.
    fn schedule_recovery(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some(file) = self.open.get_mut(i) else { return };
        let (Some(view), path) = (file.view().cloned(), file.path.clone()) else { return };
        let path = self.recovery_key(&path);
        let Some(file) = self.open.get_mut(i) else { return };
        file.recovery = Some(cx.spawn(async move |_, cx| {
            cx.background_executor().timer(RECOVERY_DELAY).await;
            let (dirty, text) = view.read_with(cx, |v, _| (v.buffer.is_dirty(), v.buffer.text()));
            if dirty {
                shed_project::recovery::write(&path, &text);
            } else {
                shed_project::recovery::remove(&path);
            }
        }));
    }

    fn save(&mut self, i: usize, cx: &mut Context<Self>) {
        if self.remote.is_some() {
            return self.remote_save(i, cx);
        }
        let Some(file) = self.open.get_mut(i) else { return };
        let Some(view) = file.view().cloned() else { return };
        let text = view.read(cx).buffer.text();
        match std::fs::write(&file.path, &text) {
            Ok(()) => {
                view.update(cx, |v, cx| {
                    v.buffer.mark_saved();
                    cx.notify();
                });
                file.disk = Disk::Same;
                file.restored = false;
                shed_project::recovery::remove(&file.path);
                self.notice = None;
                self.blame = None;
            }
            Err(e) => self.notice = Some(format!("Cannot save {}: {e}", file.name())),
        }
        cx.notify();
    }

    fn is_dirty(&self, i: usize, cx: &gpui::App) -> bool {
        self.open.get(i).and_then(OpenFile::view).is_some_and(|v| v.read(cx).buffer.is_dirty())
    }

    /// Closes an open file, asking first if it has unsaved edits.
    fn close_file(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_dirty(i, cx) {
            return self.drop_file(i, cx);
        }
        let name = self.open[i].name();
        let answer = window.prompt(
            PromptLevel::Warning,
            &format!("Save changes to “{name}”?"),
            Some("Your changes are lost if you don't save them."),
            &["Save", "Discard Changes", "Cancel"],
            cx,
        );
        let path = self.open[i].path.clone();
        let key = self.recovery_key(&path);
        cx.spawn(async move |this, cx| {
            let answer = answer.await;
            this.update(cx, |this, cx| {
                let Some(i) = this.open.iter().position(|f| f.path == path) else { return };
                match answer {
                    Ok(0) => {
                        this.save(i, cx);
                        this.drop_file(i, cx);
                    }
                    Ok(1) => {
                        shed_project::recovery::remove(&key);
                        this.drop_file(i, cx);
                    }
                    _ => {}
                }
            })
            .ok();
        })
        .detach();
    }

    /// Closes the open files whose places `which` picks (Close Others, to
    /// the Right, All): those without unsaved edits at once; for those with,
    /// one question for all of them (one alone: as Close asks).
    fn close_files(&mut self, which: impl Fn(usize) -> bool, window: &mut Window, cx: &mut Context<Self>) {
        let picked: Vec<usize> = (0..self.open.len()).filter(|&i| which(i)).collect();
        // Edited files are found again by path (a file is open once as text;
        // its diff, under the same path, never has edits).
        let dirty: Vec<PathBuf> = picked.iter().filter(|&&i| self.is_dirty(i, cx)).map(|&i| self.open[i].path.clone()).collect();
        let text_at = |this: &Self, path: &PathBuf| this.open.iter().position(|f| &f.path == path && f.view().is_some());
        // The rest at once, from the right, so the places stay right.
        let clean: Vec<usize> = picked.iter().copied().filter(|&i| !self.is_dirty(i, cx)).collect();
        for &i in clean.iter().rev() {
            self.drop_file(i, cx);
        }
        match dirty.as_slice() {
            [] => {}
            [one] => {
                if let Some(i) = text_at(self, one) {
                    self.close_file(i, window, cx);
                }
            }
            many => {
                let answer = window.prompt(
                    PromptLevel::Warning,
                    &format!("Save changes to {} files?", many.len()),
                    Some("Your changes are lost if you don't save them."),
                    &["Save All", "Discard Changes", "Cancel"],
                    cx,
                );
                let many = many.to_vec();
                cx.spawn(async move |this, cx| {
                    let answer = answer.await;
                    this.update(cx, |this, cx| {
                        for path in &many {
                            let Some(i) = this.open.iter().position(|f| &f.path == path && f.view().is_some()) else { continue };
                            match answer {
                                Ok(0) => {
                                    this.save(i, cx);
                                    this.drop_file(i, cx);
                                }
                                Ok(1) => {
                                    shed_project::recovery::remove(&this.recovery_key(path));
                                    this.drop_file(i, cx);
                                }
                                _ => {}
                            }
                        }
                    })
                    .ok();
                })
                .detach();
            }
        }
    }

    /// An open file's menu (right-click on its tab): closing it, the others,
    /// those to its right or all of them.
    fn file_menu(&self, i: usize) -> Vec<MenuEntry<Self>> {
        let n = self.open.len();
        let mut entries = vec![menu::item("Close", move |this: &mut Self, window, cx| this.close_file(i, window, cx)).icon("close")];
        if n > 1 {
            entries.push(menu::item("Close Others", move |this: &mut Self, window, cx| this.close_files(|j| j != i, window, cx)));
        }
        if i + 1 < n {
            entries.push(menu::item("Close to the Right", move |this: &mut Self, window, cx| this.close_files(|j| j > i, window, cx)));
        }
        entries.push(menu::item("Close All", move |this: &mut Self, window, cx| this.close_files(|_| true, window, cx)));
        if self.open[i].view().is_some() {
            let full = self.open[i].path.display().to_string();
            entries.extend([MenuEntry::Separator, menu::item("Copy Path", move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(full.clone())))]);
        }
        entries
    }

    fn drop_file(&mut self, i: usize, cx: &mut Context<Self>) {
        if i >= self.open.len() {
            return;
        }
        self.open.remove(i);
        self.active = match self.active {
            _ if self.open.is_empty() => None,
            Some(a) if a > i => Some(a - 1),
            Some(a) => Some(a.min(self.open.len() - 1)),
            None => None,
        };
        self.focus_editor = true;
        self.publish();
        cx.notify();
    }

    fn activate(&mut self, i: usize, cx: &mut Context<Self>) {
        self.active = Some(i);
        self.focus_editor = true;
        self.publish();
        cx.notify();
    }

    /// Takes the file as it is on disk, dropping the edits here.
    fn take_disk(&mut self, i: usize, cx: &mut Context<Self>) {
        if self.remote.is_some() {
            return self.remote_take_disk(i, cx);
        }
        let Some(file) = self.open.get_mut(i) else { return };
        let Some(view) = file.view().cloned() else { return };
        if let Ok(text) = std::fs::read_to_string(&file.path) {
            view.update(cx, |v, cx| v.reload(&text, cx));
        }
        file.disk = Disk::Same;
        file.restored = false;
        shed_project::recovery::remove(&file.path);
        cx.notify();
    }

    fn open_quick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let editor = cx.new(|cx| LineEditor::new(String::new(), cx).without_hint());
        window.focus(&editor.read(cx).focus_handle(cx), cx);
        let sub = cx.observe(&editor, |this, _, cx| this.refresh_quick(cx));
        self.quick = Some(QuickOpen { editor, results: Vec::new(), selected: 0, task: None, _sub: sub });
        cx.notify();
    }

    fn refresh_quick(&mut self, cx: &mut Context<Self>) {
        let Some(quick) = &mut self.quick else { return };
        let query = quick.editor.read(cx).text().to_string();
        if self.remote.is_some() {
            return self.remote_quick(query, cx);
        }
        quick.results = shed_project::fuzzy::rank(&query, &self.files, 14).into_iter().map(|(i, m)| (self.files[i].clone(), m)).collect();
        quick.selected = 0;
        cx.notify();
    }

    fn quick_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(quick) = &mut self.quick else { return };
        match event.keystroke.key.as_str() {
            "escape" => {
                self.quick = None;
                self.focus_editor = true;
            }
            "down" => quick.selected = (quick.selected + 1).min(quick.results.len().saturating_sub(1)),
            "up" => quick.selected = quick.selected.saturating_sub(1),
            "enter" => {
                let pick = quick.results.get(quick.selected).map(|(path, _)| self.root.join(path));
                self.quick = None;
                if let Some(path) = pick {
                    self.open_path(path, None, cx);
                }
                self.focus_editor = true;
            }
            _ => return,
        }
        let _ = window;
        cx.stop_propagation();
        cx.notify();
    }

    /// A new terminal tab in `dir`, next to this one.
    fn open_terminal(&self, dir: &Path) {
        self.conn.send_msg(ClientMsg::NewTab { bench: self.bench, cwd: Some(dir.to_path_buf()) });
    }

    fn set_exclude(&mut self, exclude: Vec<String>, cx: &mut Context<Self>) {
        self.exclude = exclude;
        self.publish();
        self.start_walk(cx);
        cx.notify();
    }

    /// Shows the search panel with the keyboard in its field, seeded with
    /// the editor's selection if there is one.
    fn open_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let selected = self
            .active
            .and_then(|i| self.open.get(i))
            .and_then(OpenFile::view)
            .map(|v| v.read(cx).buffer.selected_text())
            .filter(|t| !t.is_empty() && !t.contains('\n'));
        if self.search.is_none() {
            let query = cx.new(|cx| LineEditor::new(String::new(), cx).without_hint());
            let replace = cx.new(|cx| LineEditor::new(String::new(), cx).without_hint());
            let subs = vec![cx.observe(&query, |this, _, cx| this.schedule_search(cx))];
            self.search = Some(SearchPanel {
                query,
                replace,
                regex: false,
                case_sensitive: false,
                whole_word: false,
                results: Vec::new(),
                rows: Vec::new(),
                searched: None,
                cancel: Arc::default(),
                running: false,
                error: None,
                task: None,
                scroll: UniformListScrollHandle::new(),
                _subs: subs,
            });
        }
        let search = self.search.as_ref().unwrap();
        if let Some(text) = selected {
            search.query.update(cx, |q, cx| *q = LineEditor::selected(text, cx).without_hint());
        }
        window.focus(&search.query.read(cx).focus_handle(cx), cx);
        self.panel = Panel::Search;
        self.schedule_search(cx);
        cx.notify();
    }

    /// Searches again for what the panel asks, a moment after typing pauses;
    /// results arrive file by file.
    fn schedule_search(&mut self, cx: &mut Context<Self>) {
        let (root, files) = (self.root.clone(), self.files.clone());
        let Some(search) = &mut self.search else { return };
        let q = search.query(cx);
        if search.searched.as_ref() == Some(&q) {
            return;
        }
        search.cancel.store(true, Ordering::Relaxed);
        let cancel = Arc::new(AtomicBool::new(false));
        search.cancel = cancel.clone();
        search.searched = Some(q.clone());
        search.results.clear();
        search.rows.clear();
        search.error = shed_project::search::check(&q).err().filter(|_| !q.text.is_empty());
        search.running = search.error.is_none() && !q.text.is_empty();
        if !search.running {
            cx.notify();
            return;
        }
        if self.remote.is_some() {
            let task = self.remote_search(q, cx);
            if let Some(search) = &mut self.search {
                search.task = task;
            }
            cx.notify();
            return;
        }
        search.task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(120)).await;
            let (tx, rx) = async_channel::unbounded::<FileHits>();
            let finished = cancel.clone();
            cx.background_executor()
                .spawn(async move {
                    let _ = shed_project::search::search(&root, &files, &q, &finished, SEARCH_LIMIT, |f| {
                        let _ = tx.send_blocking(f);
                    });
                })
                .detach();
            while let Ok(found) = rx.recv().await {
                let alive = this.update(cx, |this, cx| {
                    let Some(search) = &mut this.search else { return };
                    if !Arc::ptr_eq(&search.cancel, &cancel) {
                        return;
                    }
                    let at = search.results.partition_point(|r| r.path < found.path);
                    search.results.insert(at, found);
                    search.rebuild_rows();
                    cx.notify();
                });
                if alive.is_err() {
                    return;
                }
            }
            this.update(cx, |this, cx| {
                if let Some(search) = &mut this.search
                    && Arc::ptr_eq(&search.cancel, &cancel)
                {
                    search.running = false;
                    cx.notify();
                }
            })
            .ok();
        }));
        cx.notify();
    }

    fn toggle_search_option(&mut self, which: u8, cx: &mut Context<Self>) {
        if let Some(s) = &mut self.search {
            match which {
                0 => s.case_sensitive = !s.case_sensitive,
                1 => s.whole_word = !s.whole_word,
                _ => s.regex = !s.regex,
            }
        }
        self.schedule_search(cx);
    }

    /// Opens a file at a hit, its match selected.
    fn open_hit(&mut self, file: usize, hit: usize, cx: &mut Context<Self>) {
        let Some(search) = &self.search else { return };
        let Some(found) = search.results.get(file) else { return };
        let Some(h) = found.hits.get(hit).cloned() else { return };
        let path = self.root.join(&found.path);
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

    /// Replaces every match in every file found, after asking. Files open
    /// with unsaved edits are left alone.
    fn replace_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(search) = &self.search else { return };
        let Some(q) = search.searched.clone() else { return };
        let with = search.replace.read(cx).text().to_string();
        let files: Vec<PathBuf> = search.results.iter().map(|r| self.root.join(&r.path)).collect();
        let count: usize = search.results.iter().flat_map(|r| &r.hits).map(|h| h.ranges.len()).sum();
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
            this.update(cx, |this, cx| {
                if this.remote.is_some() {
                    return this.remote_replace_all(files, q, with, cx);
                }
                let mut skipped = Vec::new();
                for path in &files {
                    if let Some(i) = this.open.iter().position(|f| &f.path == path)
                        && this.is_dirty(i, cx)
                    {
                        skipped.push(this.open[i].name());
                        continue;
                    }
                    let Ok(text) = std::fs::read_to_string(path) else { continue };
                    if let Ok((new, n)) = shed_project::search::replace(&text, &q, &with)
                        && n > 0
                    {
                        let _ = std::fs::write(path, new);
                    }
                }
                this.notice = (!skipped.is_empty()).then(|| format!("Not replaced in {} (unsaved changes)", skipped.join(", ")));
                if let Some(s) = &mut this.search {
                    s.searched = None;
                }
                this.schedule_search(cx);
            })
            .ok();
        })
        .detach();
    }

    fn render_search(&self, ui: &UiColors, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let search = self.search.as_ref()?;
        let accent = self.accent;
        let toggle = |id: &'static str, label: &'static str, on: bool, which: u8, tip: &'static str| {
            div()
                .id(id)
                .px_1()
                .rounded_sm()
                .cursor_pointer()
                .text_size(px(11.0 * self.z()))
                .text_color(hsla(if on { ui.text } else { ui.text_dim }))
                .when(on, |d| d.bg(hsla_alpha(accent, 0.3)))
                .hover(|s| s.bg(hsla(ui.tab_hover)))
                .tooltip(menu::tooltip(tip))
                .on_click(cx.listener(move |this, _, _, cx| this.toggle_search_option(which, cx)))
                .child(label)
        };
        let matches: usize = search.results.iter().map(|r| r.hits.len()).sum();
        let status = match (&search.error, search.running, matches) {
            (Some(e), _, _) => e.lines().last().unwrap_or("").to_string(),
            (None, true, 0) => "Searching…".into(),
            (None, true, n) => format!("{n} lines so far…"),
            (None, false, 0) if search.searched.as_ref().is_some_and(|q| !q.text.is_empty()) => "No matches".into(),
            (None, false, 0) => String::new(),
            (None, false, n) => format!("{n} lines in {} files{}", search.results.len(), if n >= SEARCH_LIMIT { " (stopped at the limit)" } else { "" }),
        };
        let list = uniform_list("search-results", search.rows.len(), cx.processor(|this, range, _, cx| this.render_hits(range, cx)))
            .track_scroll(&search.scroll)
            .flex_1()
            .min_h_0();
        let list = crate::scrollbar::with_bar(list, crate::scrollbar::Source::uniform(&search.scroll), &self.bars.search, ui).flex_1();
        Some(
            div()
                .size_full()
                .flex()
                .flex_col()
                .gap_1()
                .p_2()
                .text_size(px(12.0 * self.z()))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(div().flex_1().min_w_0().child(search.query.clone()))
                        .child(toggle("s-case", "Aa", search.case_sensitive, 0, "Match case"))
                        .child(toggle("s-word", "W", search.whole_word, 1, "Whole words"))
                        .child(toggle("s-regex", ".*", search.regex, 2, "Regular expression")),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(div().flex_1().min_w_0().child(search.replace.clone()))
                        .child(
                            div()
                                .id("replace-all")
                                .px_1p5()
                                .rounded_sm()
                                .border_1()
                                .border_color(hsla(ui.divider))
                                .cursor_pointer()
                                .text_size(px(11.0 * self.z()))
                                .text_color(hsla(ui.text_dim))
                                .hover(|s| s.bg(hsla(ui.tab_hover)).text_color(hsla(ui.text)))
                                .on_click(cx.listener(|this, _, window, cx| this.replace_all(window, cx)))
                                .child("Replace All…"),
                        ),
                )
                .child(div().text_size(px(11.0 * self.z())).text_color(hsla(if search.error.is_some() { ui.danger } else { ui.text_dim })).child(status))
                .child(list)
                .into_any_element(),
        )
    }

    fn render_hits(&mut self, range: std::ops::Range<usize>, cx: &mut Context<Self>) -> Vec<gpui::AnyElement> {
        let ui = current_ui(cx);
        let accent = self.accent;
        let Some(search) = &self.search else { return Vec::new() };
        range
            .filter_map(|i| {
                let (f, hit) = *search.rows.get(i)?;
                let found = search.results.get(f)?;
                let row = div().id(("hit", i)).h(px(ROW_HEIGHT * self.z())).flex().items_center().gap_1p5().px_1().rounded_sm().cursor_pointer().hover(|s| s.bg(hsla(ui.tab_hover)));
                Some(match hit {
                    None => {
                        let name = found.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                        let dir = found.path.parent().map(|p| p.display().to_string()).unwrap_or_default();
                        row.child(svg().path(icon("file")).size(px(13.0)).flex_none().text_color(hsla(ui.text_dim)))
                            .child(div().flex_none().text_color(hsla(ui.text)).child(name))
                            .child(div().flex_1().min_w_0().truncate().text_color(hsla(ui.text_dim)).child(dir))
                            .child(div().flex_none().text_color(hsla(ui.text_dim)).child(found.hits.len().to_string()))
                            .on_click(cx.listener(move |this, _, _, cx| this.open_hit(f, 0, cx)))
                            .into_any_element()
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
                            .map(|r| (r.start - lead..r.end - lead, HighlightStyle { background_color: Some(hsla_alpha(accent, 0.35)), ..Default::default() }))
                            .collect();
                        row.pl(px(20.0))
                            .child(div().flex_none().w(px(36.0)).text_color(hsla(ui.text_dim)).child((hit.line + 1).to_string()))
                            .child(div().flex_1().min_w_0().truncate().text_color(hsla(ui.text)).child(StyledText::new(text).with_highlights(highlights)))
                            .on_click(cx.listener(move |this, _, _, cx| this.open_hit(f, h, cx)))
                            .into_any_element()
                    }
                })
            })
            .collect()
    }

    /// The field naming a new file or folder, over the tree.
    fn render_new_entry(&self, ui: &UiColors) -> Option<impl IntoElement> {
        let (folder, dir, editor, _) = self.new_entry.as_ref()?;
        let rel = folder.strip_prefix(&self.root).ok().filter(|r| !r.as_os_str().is_empty()).map(|r| format!("{}/", r.display()));
        let what = if *dir { "New folder" } else { "New file" };
        let label = match rel {
            Some(r) => format!("{what} in {r} (a/b makes folders too)"),
            None => format!("{what} (a/b makes folders too)"),
        };
        Some(
            div()
                .flex()
                .flex_col()
                .flex_none()
                .gap_1()
                .px_2()
                .py_1p5()
                .border_b_1()
                .border_color(hsla(ui.divider))
                .text_size(px(12.0 * self.z()))
                .child(div().text_color(hsla(ui.text_dim)).truncate().child(label))
                .child(div().px_1().rounded_sm().border_1().border_color(hsla(self.accent)).bg(hsla(ui.tab_active)).child(editor.clone())),
        )
    }

    fn render_panel_switch(&self, ui: &UiColors, cx: &mut Context<Self>) -> impl IntoElement {
        let accent = self.accent;
        let z = self.z();
        let tabs: Vec<(&'static str, &'static str, &'static str, Panel)> = {
            let mut t = vec![("panel-files", "folder", "Files", Panel::Files), ("panel-search", "search", "Search", Panel::Search)];
            if self.git.is_some() {
                t.push(("panel-changes", "branch", "Changes", Panel::Changes));
                t.push(("panel-history", "history", "History", Panel::History));
            }
            t
        };
        // Labels as long as the panel has room for them: else only the shown
        // panel's, else none (each name on hover).
        let label_w = |label: &str| 7.2 * z * label.chars().count() as f32;
        let icon_w = 13.0 + 16.0;
        let all: f32 = tabs.iter().map(|(_, _, l, _)| icon_w + 4.0 + label_w(l)).sum();
        let active: f32 = tabs.iter().map(|(_, _, l, p)| icon_w + if *p == self.panel { 4.0 + label_w(l) } else { 0.0 }).sum();
        // (Files has its "new" button at the right.)
        let room = self.tree_width - if self.panel == Panel::Files { 28.0 } else { 0.0 };
        let labelled = |panel: Panel| all <= room || (active <= room && panel == self.panel);
        let tab = |id: &'static str, glyph: &'static str, label: &'static str, panel: Panel| {
            let on = self.panel == panel;
            let show = labelled(panel);
            let tip = match (panel, show) {
                (Panel::Search, _) => Some("Search in files (Ctrl+Shift+F)"),
                (_, false) => Some(label),
                _ => None,
            };
            div()
                .id(id)
                .flex()
                .flex_none()
                .items_center()
                .gap_1()
                .px_2()
                .h_full()
                .cursor_pointer()
                .text_size(px(12.0 * z))
                .text_color(hsla(if on { ui.text } else { ui.text_dim }))
                .when(on, |d| d.border_b_2().border_color(hsla(accent)))
                .hover(|s| s.text_color(hsla(ui.text)))
                .when_some(tip, |d, tip| d.tooltip(menu::tooltip(tip)))
                .child(svg().path(icon(glyph)).size(px(13.0)).text_color(hsla(if on { ui.text } else { ui.text_dim })))
                .when(show, |d| d.child(label))
        };
        div()
            .flex()
            .flex_none()
            .h(px(28.0))
            // Never past the panel, over the editor.
            .overflow_hidden()
            .border_b_1()
            .border_color(hsla(ui.divider))
            .children(tabs.into_iter().map(|(id, glyph, label, panel)| {
                tab(id, glyph, label, panel).on_click(cx.listener(move |this, _, window, cx| match panel {
                    Panel::Search => this.open_search(window, cx),
                    Panel::History => this.open_history(None, cx),
                    Panel::Changes => {
                        this.panel = Panel::Changes;
                        this.git_refresh(cx);
                        cx.notify();
                    }
                    other => {
                        this.panel = other;
                        cx.notify();
                    }
                }))
            }))
            .when(self.panel == Panel::Files, |d| {
                d.child(div().flex_1()).child(
                    div()
                        .id("files-new")
                        .flex()
                        .flex_none()
                        .items_center()
                        .px_2()
                        .h_full()
                        .cursor_pointer()
                        .hover(|s| s.bg(hsla(ui.tab_hover)))
                        .tooltip(menu::tooltip("New file or folder"))
                        .on_mouse_down(MouseButton::Left, cx.listener(|this, e: &MouseDownEvent, _, cx| {
                            let entries = vec![
                                menu::item("New File…", |this: &mut Self, window, cx| this.start_new_entry(this.new_entry_folder(), false, window, cx)).icon("plus"),
                                menu::item("New Folder…", |this: &mut Self, window, cx| this.start_new_entry(this.new_entry_folder(), true, window, cx)).icon("folder"),
                            ];
                            this.open_menu(e.position, entries, cx);
                        }))
                        .child(svg().path(icon("plus")).size(px(13.0)).text_color(hsla(ui.text_dim))),
                )
            })
    }

    fn on_resize(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        let Some((x0, w0)) = self.resizing else { return };
        if event.pressed_button != Some(MouseButton::Left) {
            self.resizing = None;
            return;
        }
        self.tree_width = (w0 + f32::from(event.position.x) - x0).clamp(160.0, 900.0);
        cx.notify();
    }

    /// Puts a file (or the editor's selection, with where it is from) into
    /// the bench's AI tab's prompt.
    fn send_to_ai(&mut self, path: Option<PathBuf>, cx: &mut Context<Self>) {
        let active = self.active.and_then(|i| self.open.get(i));
        let (path, text) = match (path, active) {
            (Some(p), _) => (p.clone(), format!("{} ", p.display())),
            (None, Some(file)) => {
                let rel = file.path.strip_prefix(&self.root).unwrap_or(&file.path).display().to_string();
                let selection = file.view().map(|v| {
                    let b = &v.read(cx).buffer;
                    let r = b.selection().range();
                    (b.slice(r.clone()), b.line_of(r.start) + 1, b.line_of(r.end) + 1)
                });
                match selection {
                    Some((text, a, b)) if !text.is_empty() => {
                        let lang = file.lang.map(|l| l.name.to_lowercase()).unwrap_or_default();
                        (file.path.clone(), format!("In {rel}, lines {a}–{b}:\n```{lang}\n{text}\n```\n"))
                    }
                    _ => (file.path.clone(), format!("{} ", file.path.display())),
                }
            }
            (None, None) => return,
        };
        let bench = self.bench;
        let Some(state) = cx.try_global::<crate::state::AppHandle>().and_then(|h| h.0.upgrade()) else { return };
        let sent = state.update(cx, |s, cx| s.send_to_ai(bench, &path, &text, cx));
        if !sent {
            self.notice = Some("This bench has no AI tab yet: use Ask AI above to open one.".into());
            cx.notify();
        }
    }

    fn row_menu(&self, path: &Path, dir: bool) -> Vec<MenuEntry<Self>> {
        let folder = if dir { path.to_path_buf() } else { path.parent().unwrap_or(&self.root).to_path_buf() };
        let relative = path.strip_prefix(&self.root).unwrap_or(path).display().to_string();
        let (full, file, rel) = (path.display().to_string(), path.to_path_buf(), relative.clone());
        let mut entries = Vec::new();
        if !dir {
            let open = path.to_path_buf();
            entries.push(menu::item("Open", move |this: &mut Self, _, cx| this.open_path(open.clone(), None, cx)).icon("file"));
        }
        let to_ai = path.to_path_buf();
        let marked = path.to_path_buf();
        entries.push(
            menu::item("Bookmark", move |this: &mut Self, _, _| {
                let path = marked.clone();
                this.bookmark(if dir { shed_model::Bookmark::folder(path) } else { shed_model::Bookmark::file(path, None) });
            })
            .icon("bookmark")
            .tip("Keep it in the bench's bookmarks (the bookmark button on the tab bar)"),
        );
        if let Some(git) = &self.git
            && let Ok(rel) = path.strip_prefix(&git.session.repo.root)
        {
            let (a, b) = (rel.display().to_string(), rel.display().to_string());
            entries.push(menu::item("Show Changes", move |this: &mut Self, _, cx| this.open_diff(a.clone(), DiffSource::Unstaged, cx)).icon("branch"));
            entries.push(menu::item("History", move |this: &mut Self, _, cx| this.open_history(Some(b.clone()), cx)).icon("history"));
        }
        let (in_file, in_dir) = (folder.clone(), folder.clone());
        entries.extend([
            menu::item("New File…", move |this: &mut Self, window, cx| this.start_new_entry(in_file.clone(), false, window, cx)).icon("plus"),
            menu::item("New Folder…", move |this: &mut Self, window, cx| this.start_new_entry(in_dir.clone(), true, window, cx)).icon("folder"),
            MenuEntry::Separator,
            menu::item("Send to AI", move |this: &mut Self, _, cx| this.send_to_ai(Some(to_ai.clone()), cx)).icon("ai"),
            menu::item("Open Terminal Here", move |this: &mut Self, _, _| this.open_terminal(&folder)).icon("terminal"),
        ]);
        // Another workspace's files are not in this machine's file manager.
        if self.remote.is_none() {
            entries.push(menu::item("Show in File Manager", move |_, _, cx| cx.reveal_path(&file)).icon("folder"));
        }
        entries.extend([
            MenuEntry::Separator,
            menu::item("Copy Path", move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(full.clone()))),
            menu::item("Copy Relative Path", move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(relative.clone()))),
            MenuEntry::Separator,
            menu::item("Exclude from Project", move |this: &mut Self, _, cx| {
                let mut exclude = this.exclude.clone();
                let pattern = if dir { format!("/{rel}/") } else { format!("/{rel}") };
                if !exclude.contains(&pattern) {
                    exclude.push(pattern);
                }
                this.set_exclude(exclude, cx);
            }),
        ]);
        entries
    }

    /// The folder a new file goes in by default: the selected one, or the
    /// selected file's, else the project's.
    fn new_entry_folder(&self) -> PathBuf {
        let is_dir = |p: &Path| match &self.remote {
            None => p.is_dir(),
            Some(r) => r.is_dir(p),
        };
        match &self.selected {
            Some(p) if is_dir(p) => p.clone(),
            Some(p) => p.parent().filter(|d| d.starts_with(&self.root)).unwrap_or(&self.root).to_path_buf(),
            None => self.root.clone(),
        }
    }

    /// Opens the field naming a new file or folder in `folder`; a name with
    /// slashes makes the folders on the way.
    fn start_new_entry(&mut self, folder: PathBuf, dir: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.panel = Panel::Files;
        let editor = cx.new(|cx| LineEditor::new(String::new(), cx).submit_on_blur(window, cx));
        window.focus(&editor.read(cx).focus_handle(cx), cx);
        let sub = cx.subscribe(&editor, |this, _, event: &crate::line_editor::EditorEvent, cx| {
            let Some((folder, dir, _, _)) = this.new_entry.take() else { return };
            if let crate::line_editor::EditorEvent::Submit(name) = event {
                this.create_entry(&folder, name.trim(), dir, cx);
            }
            this.focus_editor = true;
            cx.notify();
        });
        self.new_entry = Some((folder, dir, editor, sub));
        cx.notify();
    }

    /// Makes the file (empty) or folder named in `folder`, and shows it:
    /// a file opens, a folder opens in the tree.
    fn create_entry(&mut self, folder: &Path, name: &str, dir: bool, cx: &mut Context<Self>) {
        if name.is_empty() {
            return;
        }
        let path = folder.join(name);
        let outside = Path::new(name).is_absolute() || Path::new(name).components().any(|c| matches!(c, std::path::Component::ParentDir));
        if self.remote.is_some() && !outside {
            return self.remote_create(path, name.to_string(), dir, cx);
        }
        let made = if outside {
            Err(std::io::Error::other("the name must stay inside the project"))
        } else if path.exists() {
            Err(std::io::Error::other("it already exists"))
        } else if dir {
            std::fs::create_dir_all(&path)
        } else {
            path.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|_| std::fs::File::create_new(&path).map(drop))
        };
        if let Err(e) = made {
            self.notice = Some(format!("Could not make {name}: {e}"));
            cx.notify();
            return;
        }
        if let Ok(rel) = path.strip_prefix(&self.root) {
            let mut files = (*self.files).clone();
            if !dir && let Err(at) = files.binary_search_by(|f| f.as_path().cmp(rel)) {
                files.insert(at, rel.to_path_buf());
            }
            self.files = Arc::new(files);
        }
        if dir {
            self.expanded.insert(path.clone());
            self.reveal(&path, cx);
        } else {
            self.open_path(path, None, cx);
        }
    }

    fn start_new_link(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let editor = cx.new(|cx| LineEditor::new(String::new(), cx).submit_on_blur(window, cx));
        window.focus(&editor.read(cx).focus_handle(cx), cx);
        let sub = cx.subscribe(&editor, |this, _, event: &crate::line_editor::EditorEvent, cx| {
            this.new_link = None;
            // The link is the bench's: shown on its tab bar and in Shed.
            if let crate::line_editor::EditorEvent::Submit(text) = event
                && let Some(link) = crate::links::parse(text)
                && let Some(state) = cx.try_global::<crate::state::AppHandle>().and_then(|h| h.0.upgrade())
                && let Some(bench) = state.read(cx).tree.bench(this.bench)
            {
                let links = crate::links::with(&bench.links, link, None);
                this.conn.send_msg(ClientMsg::SetBenchLinks { bench: this.bench, links });
            }
            cx.notify();
        });
        self.new_link = Some((editor, sub));
        cx.notify();
    }

    fn header_menu(&self) -> Vec<MenuEntry<Self>> {
        let mut entries = vec![
            menu::item("New File…", |this: &mut Self, window, cx| this.start_new_entry(this.new_entry_folder(), false, window, cx)).icon("plus"),
            menu::item("New Folder…", |this: &mut Self, window, cx| this.start_new_entry(this.new_entry_folder(), true, window, cx)).icon("folder"),
            MenuEntry::Separator,
            menu::item("Add Link…", |this: &mut Self, window, cx| this.start_new_link(window, cx)).icon("link"),
            menu::item("Open File by Name…", |this: &mut Self, window, cx| this.open_quick(window, cx)).icon("file"),
            menu::item("Refresh", |this: &mut Self, _, cx| this.refresh(cx)).icon("refresh"),
        ];
        if !self.exclude.is_empty() {
            entries.push(MenuEntry::Separator);
            for pattern in &self.exclude {
                let p = pattern.clone();
                entries.push(
                    menu::item(format!("Include “{pattern}” Again"), move |this: &mut Self, _, cx| {
                        let exclude = this.exclude.iter().filter(|e| **e != p).cloned().collect();
                        this.set_exclude(exclude, cx);
                    })
                    .icon("close"),
                );
            }
        }
        entries
    }

    fn render_rows(&mut self, range: std::ops::Range<usize>, cx: &mut Context<Self>) -> Vec<gpui::AnyElement> {
        let ui = current_ui(cx);
        let accent = self.accent;
        let selected = self.selected_index();
        let active = self.active.and_then(|i| self.open.get(i)).map(|f| f.path.clone());
        let recent: Vec<&PathBuf> = self.recent.iter().filter(|(_, at)| at.elapsed() < RECENT).map(|(p, _)| p).collect();
        range
            .filter_map(|i| {
                let row = self.rows.get(i)?;
                let (path, dir) = (row.path.clone(), row.dir);
                let open = dir && self.expanded.contains(&row.path);
                let changed = recent.iter().any(|p| if dir { p.starts_with(&row.path) } else { **p == row.path });
                let color = if row.hidden { ui.text_dim } else { ui.text };
                let mut el = div()
                    .id(i)
                    .h(px(ROW_HEIGHT * self.z()))
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .pl(px(8.0 + row.depth as f32 * INDENT))
                    .pr_2()
                    .cursor_pointer()
                    .text_color(hsla(color))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        window.focus(&this.tree_focus, cx);
                        this.click_row(i, cx);
                    }))
                    .on_mouse_down(MouseButton::Right, cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                        this.selected = Some(path.clone());
                        let entries = this.row_menu(&path, dir);
                        this.open_menu(e.position, entries, cx);
                    }));
                el = if selected == Some(i) {
                    el.bg(hsla_alpha(accent, 0.25))
                } else if active.as_ref() == Some(&row.path) {
                    el.bg(hsla_alpha(accent, 0.12))
                } else {
                    el.hover(|s| s.bg(hsla(ui.tab_hover)))
                };
                let chevron = if !dir { "" } else if open { "▾" } else { "▸" };
                let glyph = if dir { "folder" } else { "file" };
                let glyph_color = if dir { ui.ink(accent) } else { ui.text_dim };
                Some(
                    el.child(div().w(px(10.0)).flex_none().text_color(hsla(ui.text_dim)).child(chevron))
                        .child(svg().path(icon(glyph)).size(px(14.0)).flex_none().text_color(hsla(glyph_color)))
                        .child(div().flex_1().min_w_0().truncate().child(row.name.clone()))
                        .when(changed, |el| el.child(div().flex_none().size(px(6.0)).rounded_full().bg(hsla(ui.ink(accent)))))
                        .into_any_element(),
                )
            })
            .collect()
    }

    fn render_header(&self, ui: &UiColors, cx: &mut Context<Self>) -> impl IntoElement {
        let name = self.root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| self.root.display().to_string());
        let button = |id: &'static str, glyph: &'static str, label: &'static str| {
            div()
                .id(id)
                .flex()
                .items_center()
                .gap_1p5()
                .px_2()
                .py_1()
                .rounded_md()
                .cursor_pointer()
                .text_color(hsla(ui.text_dim))
                .hover(|s| s.bg(hsla(ui.tab_hover)).text_color(hsla(ui.text)))
                .child(svg().path(icon(glyph)).size(px(14.0)).text_color(hsla(ui.text_dim)))
                .child(label)
        };
        let root = self.root.clone();
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap_2()
            .h(px(36.0))
            .px_3()
            .border_b_1()
            .border_color(hsla(ui.divider))
            .bg(hsla(ui.background))
            .child(svg().path(icon("project")).size(px(16.0)).flex_none().text_color(hsla(ui.ink(self.accent))))
            .child(div().flex_none().text_size(px(14.0 * self.z())).text_color(hsla(ui.text)).child(name))
            .children(self.render_branch_chip(ui, cx))
            .child(div().flex_1().min_w_0().truncate().text_size(px(12.0 * self.z())).text_color(hsla(ui.text_dim)).child(match self.remote {
                // This machine's home is not that workspace's.
                Some(_) => self.root.display().to_string(),
                None => shed_save::home_relative(&self.root),
            }))
            .when_some(self.new_link.as_ref().map(|(e, _)| e.clone()), |d, e| {
                d.child(div().flex_none().w(px(320.0)).text_size(px(12.0 * self.z())).child(e))
                    .child(div().flex_none().text_size(px(11.0 * self.z())).text_color(hsla(ui.text_dim)).child("name url"))
            })
            .child(button("project-open", "file", "Open File").tooltip(menu::tooltip("Open a file by name (Ctrl+P)")).on_click(cx.listener(|this, _, window, cx| this.open_quick(window, cx))))
            .child(button("project-ai", "ai", "Ask AI").tooltip(menu::tooltip("Go to the AI tab for this project, or open one")).on_click(cx.listener(|this, _, _, cx| {
                let (bench, root) = (this.bench, this.root.clone());
                if let Some(state) = cx.try_global::<crate::state::AppHandle>().and_then(|h| h.0.upgrade()) {
                    state.update(cx, |s, _| s.open_ai_for(bench, root));
                }
            })))
            .child(button("project-terminal", "terminal", "Terminal").tooltip(menu::tooltip("A terminal tab in the project's folder")).on_click(cx.listener(|this, _, _, _| this.open_terminal(&this.root.clone()))))
            .when(self.remote.is_none(), |d| d.child(button("project-files", "folder", "File Manager").tooltip(menu::tooltip("Open the project's folder in your file manager")).on_click(move |_, _, cx| cx.open_with_system(&root))))
            .child(button("project-refresh", "refresh", "Refresh").tooltip(menu::tooltip("Read the project's files and Git state again")).on_click(cx.listener(|this, _, _, cx| this.refresh(cx))))
            .child(
                div()
                    .id("project-more")
                    .p_1()
                    .rounded_md()
                    .cursor_pointer()
                    .hover(|s| s.bg(hsla(ui.tab_hover)))
                    .tooltip(menu::tooltip("More: new file or folder, add a link, open a file by name, refresh"))
                    .on_mouse_down(MouseButton::Left, cx.listener(|this, e: &MouseDownEvent, _, cx| {
                        let entries = this.header_menu();
                        this.open_menu(e.position, entries, cx);
                    }))
                    .child(svg().path(icon("more")).size(px(14.0)).text_color(hsla(ui.text_dim))),
            )
    }

    fn render_strip(&self, ui: &UiColors, cx: &mut Context<Self>) -> impl IntoElement {
        let accent = self.accent;
        let mut strip = div().id("file-strip").flex().flex_none().h(px(30.0)).overflow_x_scroll().bg(hsla(ui.background)).border_b_1().border_color(hsla(ui.divider));
        for (i, file) in self.open.iter().enumerate() {
            let active = self.active == Some(i);
            let dirty = file.view().is_some_and(|v| v.read(cx).buffer.is_dirty());
            let mut el = div()
                .id(("file", i))
                .group("file")
                .flex()
                .flex_none()
                .items_center()
                .gap_1p5()
                .h_full()
                .pl_3()
                .pr_1()
                .border_r_1()
                .border_color(hsla(ui.divider))
                .cursor_pointer()
                .text_size(px(12.0 * self.z()))
                .text_color(hsla(if active { ui.text } else { ui.text_dim }))
                .on_click(cx.listener(move |this, _, _, cx| this.activate(i, cx)))
                .on_mouse_down(MouseButton::Middle, cx.listener(move |this, _, window, cx| this.close_file(i, window, cx)))
                .on_mouse_down(MouseButton::Right, cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                    let entries = this.file_menu(i);
                    this.open_menu(e.position, entries, cx);
                }))
                .child(match &file.content {
                    Content::Diff(d) => d.title(),
                    _ => file.name(),
                });
            el = if active { el.bg(hsla(ui.tab_active)).border_t_2().border_color(hsla(accent)) } else { el.hover(|s| s.bg(hsla(ui.tab_hover))) };
            if file.disk != Disk::Same {
                el = el.child(div().text_color(hsla(ui.danger)).child("!"));
            }
            el = el.child(
                div()
                    .id(("close-file", i))
                    .flex_none()
                    .size(px(16.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_sm()
                    .cursor_pointer()
                    .hover(|s| s.bg(hsla(ui.divider)))
                    .tooltip(menu::tooltip(if dirty { "Close the file (it has unsaved changes: asks first); middle-click closes too" } else { "Close the file (middle-click closes too)" }))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.close_file(i, window, cx);
                    }))
                    .child(if dirty {
                        div().size(px(7.0)).rounded_full().bg(hsla(ui.text)).into_any_element()
                    } else {
                        svg().path(icon("close")).size(px(10.0)).text_color(hsla(ui.text_dim)).invisible().group_hover("file", |s| s.visible()).into_any_element()
                    }),
            );
            strip = strip.child(el);
        }
        strip
    }

    fn render_bar(&self, ui: &UiColors, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let i = self.active?;
        let file = self.open.get(i)?;
        if file.disk == Disk::Same && !file.restored {
            return self.render_conflict_bar(i, ui, cx);
        }
        let (text, color, actions): (String, Rgb, Vec<(&'static str, u8)>) = match (file.disk, file.restored) {
            (Disk::Changed, _) => ("Changed on disk while you were editing it.".into(), ui.danger, vec![("Take the Disk's Version", 0), ("Keep Mine", 1)]),
            (Disk::Deleted, _) => ("Deleted on disk. Saving writes it again.".into(), ui.danger, vec![("Close", 2)]),
            (_, true) => ("Unsaved changes from before were brought back.".into(), self.accent, vec![("Discard Them", 0), ("Keep", 1)]),
            _ => return None,
        };
        let mut bar = div()
            .flex()
            .flex_none()
            .items_center()
            .gap_2()
            .px_3()
            .py_1()
            .text_size(px(12.0 * self.z()))
            .bg(hsla_alpha(color, 0.18))
            .text_color(hsla(ui.text))
            .child(div().flex_1().child(text));
        for (label, action) in actions {
            bar = bar.child(
                div()
                    .id(label)
                    .px_2()
                    .rounded_sm()
                    .border_1()
                    .border_color(hsla(ui.divider))
                    .cursor_pointer()
                    .hover(|s| s.bg(hsla(ui.tab_hover)))
                    .child(label)
                    .on_click(cx.listener(move |this, _, window, cx| match action {
                        0 => this.take_disk(i, cx),
                        1 => {
                            if let Some(f) = this.open.get_mut(i) {
                                f.disk = Disk::Same;
                                f.restored = false;
                            }
                            cx.notify();
                        }
                        _ => this.close_file(i, window, cx),
                    })),
            );
        }
        Some(bar.into_any_element())
    }

    /// Reads blame for the shown file, off the UI thread, unless it is had or coming.
    fn load_blame(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let Some(git) = &self.git else { return };
        if self.blame.as_ref().is_some_and(|(p, _)| *p == path) || self.blame_task.as_ref().is_some_and(|(p, _)| *p == path) {
            return;
        }
        let Ok(rel) = path.strip_prefix(&git.session.repo.root) else { return };
        let (repo, rel, p) = (git.session.repo.clone(), rel.display().to_string(), path.clone());
        // Another workspace's blame is one of its calls.
        let remote = self.remote.as_ref().map(|r| r.ws.call(shed_api::calls::Call::GitBlame(shed_api::calls::GitFilePath { tab: r.tab.clone(), path: rel.clone() })));
        let task = cx.spawn(async move |this, cx| {
            let lines = match remote {
                Some(reply) => match reply.await {
                    Ok(shed_api::calls::Reply::Blame(lines)) => {
                        lines.into_iter().map(|l| shed_git::BlameLine { hash: l.hash, author: l.author, time: l.time as u64, summary: l.summary }).collect()
                    }
                    _ => Vec::new(),
                },
                None => cx.background_executor().spawn(async move { repo.blame(&rel).unwrap_or_default() }).await,
            };
            this.update(cx, |this, cx| {
                this.blame = Some((p, lines));
                this.blame_task = None;
                cx.notify();
            })
            .ok();
        });
        self.blame_task = Some((path, task));
    }

    fn render_status(&mut self, ui: &UiColors, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let i = self.active?;
        let file = self.open.get(i)?;
        let rel = file.path.strip_prefix(&self.root).unwrap_or(&file.path).display().to_string();
        let mut parts = vec![rel];
        let mut blame_text = None;
        let path = file.path.clone();
        // A Markdown file drawn: no cursor, nothing to wrap.
        let viewing = file.viewing().is_some();
        let markdown = file.md.is_some();
        if let Some(view) = file.view().filter(|_| viewing) {
            parts.push("Markdown".into());
            if view.read(cx).buffer.is_dirty() {
                parts.push("modified".into());
            }
        } else if let Some(view) = file.view() {
            let b = &view.read(cx).buffer;
            let (line, col) = b.line_col(b.selection().head);
            if self.blame_on && !b.is_dirty() {
                match &self.blame {
                    Some((p, lines)) if *p == path => {
                        blame_text = lines.get(line).map(|l| {
                            if l.hash.chars().all(|c| c == '0') {
                                "not committed yet".to_string()
                            } else {
                                format!("{} · {}, {} · {}", l.hash, l.author, crate::ai_view::ago(l.time), l.summary)
                            }
                        });
                    }
                    _ => blame_text = Some("…".into()),
                }
            }
            parts.push(format!("Ln {}, Col {}", line + 1, col + 1));
            if let Some(lang) = file.lang {
                parts.push(lang.name.into());
            }
            parts.push(if b.indent.starts_with('\t') { "Tabs".into() } else { format!("Spaces: {}", b.indent.len()) });
            if b.line_ending == shed_text::LineEnding::Crlf {
                parts.push("CRLF".into());
            }
            if b.is_dirty() {
                parts.push("modified".into());
            }
        }
        Some(
            div()
                .flex_none()
                .h(px(22.0))
                .px_3()
                .flex()
                .items_center()
                .text_size(px(11.0 * self.z()))
                .text_color(hsla(ui.text_dim))
                .bg(hsla(ui.background))
                .border_t_1()
                .border_color(hsla(ui.divider))
                .child(div().flex_1().min_w_0().truncate().child(parts.join("  ·  ")))
                .when_some(blame_text, |d, t| d.child(div().flex_none().max_w(px(520.0)).truncate().text_color(hsla(ui.text)).child(t)))
                .when(markdown, |d| d.child(self.render_md_switch(i, viewing, ui, cx)))
                // A mode: long lines wrap at the edge, or run on.
                .when(!viewing, |d| d.child({
                    let on = self.settings.config.editor.wrap;
                    div()
                        .id("wrap-toggle")
                        .flex_none()
                        .ml_2()
                        .px_1()
                        .rounded_sm()
                        .cursor_pointer()
                        .when(on, |d| d.bg(hsla_alpha(self.accent, 0.25)).text_color(hsla(ui.text)))
                        .hover(|s| s.bg(hsla(ui.tab_hover)))
                        .tooltip(menu::tooltip("Wrap long lines at the edge (Alt+Z)"))
                        .on_click(cx.listener(move |this, _, _, cx| this.set_wrap(!on, cx)))
                        .child("Wrap")
                }))
                .when(self.git.is_some() && !viewing, |d| {
                    let on = self.blame_on;
                    d.child(
                        div()
                            .id("blame-toggle")
                            .flex_none()
                            .ml_2()
                            .px_1()
                            .rounded_sm()
                            .cursor_pointer()
                            .when(on, |d| d.bg(hsla_alpha(self.accent, 0.25)).text_color(hsla(ui.text)))
                            .hover(|s| s.bg(hsla(ui.tab_hover)))
                            .tooltip(menu::tooltip("Blame: who last changed the cursor's line"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.blame_on = !this.blame_on;
                                this.blame = None;
                                cx.notify();
                            }))
                            .child("Blame"),
                    )
                }),
        )
    }

    /// A Markdown file's View and Edit, side by side in the status bar:
    /// the one showing is marked.
    fn render_md_switch(&self, i: usize, viewing: bool, ui: &UiColors, cx: &mut Context<Self>) -> impl IntoElement {
        let (view_tip, edit_tip) = if cfg!(target_os = "macos") {
            ("Show the file drawn: headings, tables, pictures, diagrams (Cmd+Shift+V switches)", "Edit the file's text (Cmd+Shift+V switches)")
        } else {
            ("Show the file drawn: headings, tables, pictures, diagrams (Ctrl+Shift+V switches)", "Edit the file's text (Ctrl+Shift+V switches)")
        };
        let z = self.z();
        let side = |id: &'static str, icon_name: &'static str, label: &'static str, on: bool, tip: &'static str| {
            div()
                .id(id)
                .flex()
                .items_center()
                .gap_1()
                .px_1p5()
                .cursor_pointer()
                .text_color(hsla(if on { ui.text } else { ui.text_dim }))
                .when(on, |d| d.bg(hsla_alpha(self.accent, 0.25)))
                .hover(|s| s.bg(hsla(ui.tab_hover)).text_color(hsla(ui.text)))
                .tooltip(menu::tooltip(tip))
                .child(svg().path(icon(icon_name)).size(px(11.0 * z)).text_color(hsla(if on { ui.text } else { ui.text_dim })))
                .child(label)
        };
        div()
            .flex()
            .flex_none()
            .ml_2()
            .rounded_sm()
            .overflow_hidden()
            .border_1()
            .border_color(hsla(ui.divider))
            .child(side("md-view", "eye", "View", viewing, view_tip).on_click(cx.listener(move |this, _, _, cx| this.set_md_viewing(i, true, cx))))
            .child(side("md-edit", "pencil", "Edit", !viewing, edit_tip).on_click(cx.listener(move |this, _, _, cx| this.set_md_viewing(i, false, cx))))
    }

    /// Changes an open picture's zoom: `None` fits it, else a step in or out
    /// (from fitted, as large as it shows in about this window).
    fn zoom_picture(&mut self, i: usize, to: Option<crate::picture::Zoom>, inward: bool, window: &Window, cx: &mut Context<Self>) {
        let Some(Content::Picture(p, zoom)) = self.open.get_mut(i).map(|f| &mut f.content) else { return };
        *zoom = match to {
            Some(z) => z,
            None => {
                let fitted = p.as_ref().and_then(|p| p.size).map_or(1.0, |(w, h)| {
                    let room = window.viewport_size();
                    (f32::from(room.width) * 0.6 / w as f32).min(f32::from(room.height) * 0.8 / h as f32).min(1.0)
                });
                zoom.step(inward, fitted)
            }
        };
        cx.notify();
    }

    /// An open picture: its size and the zoom above it, then the picture.
    /// Ctrl+wheel zooms too.
    fn render_picture(&self, i: usize, p: &crate::picture::Picture, zoom: crate::picture::Zoom, ui: &UiColors, cx: &mut Context<Self>) -> gpui::AnyElement {
        use crate::picture::Zoom;
        let button = |id: &'static str, label: &'static str, on: bool| {
            div()
                .id(id)
                .px_1p5()
                .rounded_sm()
                .border_1()
                .border_color(hsla(ui.divider))
                .cursor_pointer()
                .text_color(hsla(if on { ui.ink(self.accent) } else { ui.text_dim }))
                .when(on, |d| d.bg(hsla_alpha(self.accent, 0.2)))
                .hover(|s| s.bg(hsla(ui.tab_hover)).text_color(hsla(ui.text)))
                .child(label)
        };
        let scale = match zoom {
            Zoom::Fit => String::new(),
            Zoom::Scale(s) => format!("{:.0}%", s * 100.0),
        };
        let has_size = p.size.is_some();
        let bar = div()
            .flex()
            .flex_none()
            .items_center()
            .gap_2()
            .px_3()
            .py_1()
            .text_size(px(12.0 * self.z()))
            .border_b_1()
            .border_color(hsla(ui.divider))
            .child(div().flex_1().min_w_0().truncate().text_color(hsla(ui.text_dim)).child(crate::picture::describe(p)))
            .when(has_size, |d| {
                d.child(div().text_color(hsla(ui.text_dim)).child(scale))
                    .child(button("picture-out", "−", false).tooltip(menu::tooltip("Zoom out")).on_click(cx.listener(move |this, _, window, cx| this.zoom_picture(i, None, false, window, cx))))
                    .child(button("picture-in", "+", false).tooltip(menu::tooltip("Zoom in")).on_click(cx.listener(move |this, _, window, cx| this.zoom_picture(i, None, true, window, cx))))
                    .child(button("picture-fit", "Fit", zoom == Zoom::Fit).tooltip(menu::tooltip("Fit the picture to the view")).on_click(cx.listener(move |this, _, window, cx| this.zoom_picture(i, Some(Zoom::Fit), false, window, cx))))
                    .child(button("picture-actual", "100%", zoom == Zoom::Scale(1.0)).tooltip(menu::tooltip("The picture at its own size")).on_click(cx.listener(move |this, _, window, cx| this.zoom_picture(i, Some(Zoom::Scale(1.0)), false, window, cx))))
            });
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(bar)
            .child(
                div()
                    .id("picture")
                    .flex_1()
                    .min_h_0()
                    .bg(hsla(ui.background))
                    .on_scroll_wheel(cx.listener(move |this, e: &gpui::ScrollWheelEvent, window, cx| {
                        if e.modifiers.control || e.modifiers.platform {
                            let up = f32::from(e.delta.pixel_delta(px(16.0)).y) > 0.0;
                            this.zoom_picture(i, None, up, window, cx);
                            cx.stop_propagation();
                        }
                    }))
                    .child(crate::picture::view(("picture-view", i), p, zoom, true, ui)),
            )
            .into_any_element()
    }

    fn render_content(&self, ui: &UiColors, cx: &mut Context<Self>) -> gpui::AnyElement {
        let empty = |label: String| {
            div()
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_2()
                .text_size(px(13.0 * self.z()))
                .text_color(hsla(ui.text_dim))
                .child(svg().path(icon("file")).size(px(28.0)).text_color(hsla(ui.divider)))
                .child(label)
                .into_any_element()
        };
        let Some(file) = self.active.and_then(|i| self.open.get(i)) else {
            return empty("Open a file from the tree, or by name with Ctrl+P".into());
        };
        match &file.content {
            Content::Text(view) => match (&self.merge_sides, file.viewing()) {
                (Some((path, ours, theirs)), _) if *path == file.path => self.render_three_ways(ours, view, theirs, ui),
                (_, Some(md)) => md.clone().into_any_element(),
                _ => view.clone().into_any_element(),
            },
            Content::Diff(_) => self.render_diff(self.active.unwrap_or(0), ui, cx),
            Content::Picture(Some(p), zoom) => self.render_picture(self.active.unwrap_or(0), p, *zoom, ui, cx),
            Content::Picture(None, _) => empty(format!("{} could not be read as a picture", file.name())),
            Content::Binary => empty(format!("{} is not text", file.name())),
            Content::TooLarge(size) => empty(format!("{} is too large to open here ({} MB)", file.name(), size / (1024 * 1024))),
            Content::Loading => empty(format!("Reading {}…", file.name())),
            Content::Unreadable(why) => empty(why.clone()),
        }
    }

    fn render_quick(&self, ui: &UiColors, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let quick = self.quick.as_ref()?;
        let accent = self.accent;
        let rows = quick.results.iter().enumerate().map(|(n, (rel, matched))| {
            let path = rel.display().to_string();
            let highlights: Vec<(std::ops::Range<usize>, HighlightStyle)> = path
                .char_indices()
                .enumerate()
                .filter(|(ci, _)| matched.binary_search(&(*ci as u32)).is_ok())
                .map(|(_, (b, c))| (b..b + c.len_utf8(), HighlightStyle { color: Some(hsla(ui.ink(accent))), ..Default::default() }))
                .collect();
            let selected = n == quick.selected;
            let full = self.root.join(rel);
            div()
                .id(("quick", n))
                .px_2()
                .py_0p5()
                .rounded_sm()
                .cursor_pointer()
                .text_color(hsla(ui.text))
                .when(selected, |d| d.bg(hsla_alpha(accent, 0.25)))
                .hover(|s| s.bg(hsla(ui.tab_hover)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.quick = None;
                    this.open_path(full.clone(), None, cx);
                }))
                .child(StyledText::new(path).with_highlights(highlights))
        });
        // Another workspace's files are counted there.
        let count = (self.remote.is_none()).then(|| format!("{} files", self.files.len()));
        Some(
            div()
                .absolute()
                .top(px(40.0))
                .left_0()
                .right_0()
                .flex()
                .justify_center()
                .child(
                    div()
                        .w(px(560.0))
                        .flex()
                        .flex_col()
                        .gap_1()
                        .p_2()
                        .rounded_md()
                        .bg(hsla(ui.tab_active))
                        .border_1()
                        .border_color(hsla(ui.divider))
                        .text_size(px(13.0 * self.z()))
                        .occlude()
                        .capture_key_down(cx.listener(Self::quick_key))
                        .child(div().flex().items_center().gap_2().child(div().flex_1().child(quick.editor.clone())).children(count.map(|c| div().text_size(px(11.0 * self.z())).text_color(hsla(ui.text_dim)).child(c))))
                        .children(rows),
                ),
        )
    }
}

/// The colour of a kind of code, from the terminal palette, so it suits
/// the theme, light or dark.
pub fn syntax_color(style: Style, p: &shed_emu::Palette) -> Rgb {
    match style {
        Style::Keyword => p.ansi[5],
        Style::String => p.ansi[2],
        Style::Comment => p.ansi[8],
        Style::Function => p.ansi[4],
        Style::Type => p.ansi[3],
        Style::Number | Style::Constant | Style::Escape => p.ansi[6],
        Style::Property => p.ansi[12],
        Style::Tag => p.ansi[1],
        Style::Attribute => p.ansi[11],
        Style::Builtin => p.ansi[9],
        Style::Label => p.ansi[13],
        Style::Heading => p.ansi[4],
        Style::Punctuation => p.foreground,
    }
}

/// A folder's entries as tree rows at `depth`.
fn read_folder(dir: &Path, depth: usize) -> Vec<Row> {
    shed_project::read_folder(dir)
        .into_iter()
        .map(|e| Row { hidden: e.hidden, name: e.name.into(), path: e.path, depth, dir: e.dir })
        .collect()
}

impl MenuHost for ProjectView {
    fn menu_slot(&mut self) -> &mut Option<Menu<Self>> {
        &mut self.menu
    }

    fn menu_closed(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        // A choice may have opened a field of its own, which keeps the keyboard.
        let field_open = self.new_link.is_some() || self.new_entry.is_some() || self.quick.is_some() || self.git.as_ref().is_some_and(|g| g.has_field());
        if !field_open {
            self.focus_editor = true;
        }
        cx.notify();
    }
}

impl Render for ProjectView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Another workspace's folders the tree wants, asked for.
        if self.remote.is_some() {
            self.list_missing(cx);
        }
        if self.blame_on
            && let Some(path) = self.active.and_then(|i| self.open.get(i)).filter(|f| f.view().is_some()).map(|f| f.path.clone())
        {
            self.load_blame(path, cx);
        }
        if std::mem::take(&mut self.focus_editor) && self.quick.is_none() {
            let target = self.focus_target(cx);
            window.focus(&target, cx);
        }
        let ui = current_ui(cx);
        let tree = uniform_list("project-tree", self.rows.len(), cx.processor(|this, range, _, cx| this.render_rows(range, cx)))
            .track_scroll(&self.scroll)
            .flex_1()
            .min_h_0()
            .py_1();
        let tree = crate::scrollbar::with_bar(tree, crate::scrollbar::Source::uniform(&self.scroll), &self.bars.tree, &ui).size_full();
        let menu = self.menu.as_ref().map(|m| menu::render(m, &ui, cx));
        let notice = self.notice.clone().or_else(|| self.limited.then(|| "Not every folder can be watched (the system's limit): use Refresh to catch up.".to_string()));
        let editor = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .when(!self.open.is_empty(), |d| d.child(self.render_strip(&ui, cx)))
            .children(self.render_bar(&ui, cx))
            .when_some(notice, |d, n| d.child(div().flex_none().px_3().py_1().text_size(px(12.0 * self.z())).bg(hsla_alpha(ui.danger, 0.15)).text_color(hsla(ui.text)).child(n)))
            .child(div().flex_1().min_h_0().child(self.render_content(&ui, cx)))
            .children(self.render_status(&ui, cx));
        div()
            .key_context("Project")
            .on_key_down(cx.listener(Self::on_key))
            .on_mouse_move(cx.listener(Self::on_resize))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, _| this.resizing = None))
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .text_size(px(13.0 * self.z()))
            .child(self.render_header(&ui, cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .child(
                        div()
                            .w(px(self.tree_width))
                            .flex_none()
                            .h_full()
                            .flex()
                            .flex_col()
                            .bg(hsla(ui.background))
                            .child(self.render_panel_switch(&ui, cx))
                            .child(match self.panel {
                                Panel::Changes => div().flex_1().min_h_0().child(self.render_changes(&ui, window, cx)),
                                Panel::History => div().flex_1().min_h_0().child(self.render_history(&ui, cx)),
                                panel => match (panel, self.render_search(&ui, cx)) {
                                    (Panel::Search, Some(search)) => div().flex_1().min_h_0().child(search),
                                    _ => div()
                                        .flex_1()
                                        .min_h_0()
                                        .flex()
                                        .flex_col()
                                        .children(self.render_new_entry(&ui))
                                        .child(div().flex_1().min_h_0().track_focus(&self.tree_focus).on_key_down(cx.listener(Self::tree_key)).child(tree)),
                                },
                            }),
                    )
                    .child(
                        // The panel's edge: drag to resize.
                        div()
                            .id("panel-edge")
                            .flex_none()
                            .w(px(5.0))
                            .h_full()
                            .flex()
                            .justify_center()
                            .cursor_col_resize()
                            .on_mouse_down(MouseButton::Left, cx.listener(|this, e: &MouseDownEvent, _, cx| {
                                this.resizing = Some((f32::from(e.position.x), this.tree_width));
                                cx.stop_propagation();
                            }))
                            .child(div().w(px(1.0)).h_full().bg(hsla(ui.divider))),
                    )
                    .child(editor),
            )
            .children(self.render_quick(&ui, cx))
            .children(menu)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui::test]
    fn new_files_and_folders(cx: &mut gpui::TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        std::fs::create_dir(root.join("src")).unwrap();
        cx.update(|cx| {
            crate::theme::set_ui_scale(1.0);
            cx.set_global(crate::prompt::CurrentUi(UiColors::default()));
        });
        let project = Project { root: root.clone(), ..Default::default() };
        let (view, cx) = cx.add_window_view(|_, cx| ProjectView::new(BenchId::new(), TabId::new(), &project, Rgb::hex(0xFF8A57), KeeperConn::detached(), Settings::default(), None, cx));
        view.update(cx, |v, cx| {
            // A name with slashes makes the folders on the way, and the file opens.
            v.create_entry(&root.join("src"), "ui/button.rs", false, cx);
            assert!(root.join("src/ui/button.rs").is_file());
            assert_eq!(v.active.and_then(|i| v.open.get(i)).map(|f| f.path.clone()), Some(root.join("src/ui/button.rs")));
            v.create_entry(&root, "assets/icons", true, cx);
            assert!(root.join("assets/icons").is_dir());
            // Never over a file, nor outside the project.
            std::fs::write(root.join("src/ui/button.rs"), "kept").unwrap();
            v.create_entry(&root.join("src"), "ui/button.rs", false, cx);
            assert_eq!(std::fs::read_to_string(root.join("src/ui/button.rs")).unwrap(), "kept");
            assert!(v.notice.as_deref().is_some_and(|n| n.contains("already exists")));
            v.create_entry(&root, "../outside.txt", false, cx);
            assert!(!root.parent().unwrap().join("outside.txt").exists());
        });
    }

    /// Close Others, Close to the Right and Close All, on files without
    /// unsaved edits (those with ask first, as Close does).
    #[gpui::test]
    fn closing_others_to_the_right_and_all(cx: &mut gpui::TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        for name in ["a.txt", "b.txt", "c.txt", "d.txt"] {
            std::fs::write(root.join(name), name).unwrap();
        }
        cx.update(|cx| {
            crate::theme::set_ui_scale(1.0);
            cx.set_global(crate::prompt::CurrentUi(UiColors::default()));
        });
        let project = Project { root: root.clone(), ..Default::default() };
        let (view, cx) = cx.add_window_view(|_, cx| ProjectView::new(BenchId::new(), TabId::new(), &project, Rgb::hex(0xFF8A57), KeeperConn::detached(), Settings::default(), None, cx));
        let names = |v: &ProjectView| v.open.iter().map(|f| f.name()).collect::<Vec<_>>();
        view.update_in(cx, |v, window, cx| {
            for name in ["a.txt", "b.txt", "c.txt", "d.txt"] {
                v.open_path(root.join(name), None, cx);
            }
            assert_eq!(names(v), ["a.txt", "b.txt", "c.txt", "d.txt"]);
            let labels = |v: &ProjectView, i| v.file_menu(i).iter().filter_map(|e| if let MenuEntry::Item { label, .. } = e { Some(label.to_string()) } else { None }).collect::<Vec<_>>();
            assert_eq!(labels(v, 3), ["Close", "Close Others", "Close All", "Copy Path"], "nothing to the right of the last");
            // To the right of b.
            v.close_files(|j| j > 1, window, cx);
            assert_eq!(names(v), ["a.txt", "b.txt"]);
            // Others than b.
            v.activate(1, cx);
            v.close_files(|j| j != 1, window, cx);
            assert_eq!(names(v), ["b.txt"]);
            assert_eq!(v.active, Some(0));
            assert_eq!(labels(v, 0), ["Close", "Close All", "Copy Path"], "one file: no others");
            v.close_files(|_| true, window, cx);
            assert!(v.open.is_empty() && v.active.is_none());
        });
    }

    /// Another workspace's project: its folders, files and Git come as
    /// calls (here a fake workspace answering at once); nothing is read
    /// from this disk.
    #[gpui::test]
    fn a_remote_project_reads_and_writes_through_its_workspace(cx: &mut gpui::TestAppContext) {
        use shed_api::calls::{self as api, Call, Reply};
        use std::sync::Mutex;
        cx.update(|cx| {
            crate::theme::set_ui_scale(1.0);
            cx.set_global(crate::prompt::CurrentUi(UiColors::default()));
        });
        let calls: Arc<Mutex<Vec<Call>>> = Arc::default();
        let seen = calls.clone();
        let entry = |name: &str, dir: bool| api::FolderEntry { name: name.into(), dir, ignored: false };
        let api = shed_client::nexus_api::NexusApi::fake(Arc::new(move |ws, call| {
            assert_eq!(ws, "w1");
            seen.lock().unwrap().push(call.clone());
            match call {
                Call::ListFolder(p) if p.path.is_empty() => Ok(Reply::Folder(vec![entry("src", true), entry("README.md", false)])),
                Call::ListFolder(p) if p.path == "src" => Ok(Reply::Folder(vec![entry("main.rs", false)])),
                Call::ReadFile(p) => Ok(Reply::File(api::FileContent {
                    path: p.path.clone(),
                    kind: api::FileKind::Text,
                    text: format!("text of {}\n", p.path),
                    lang: None,
                    highlights: Vec::new(),
                    picture: None,
                    size: 10.0,
                })),
                Call::GitStatus(_) => Ok(Reply::GitStatus(api::GitStatus {
                    repo: true,
                    branch: Some("main".into()),
                    files: vec![api::GitFile { path: "README.md".into(), staged: String::new(), unstaged: "M".into(), conflict: false, from: None }],
                    root: Some("/srv/app".into()),
                    head: Some("abc12345".into()),
                    ..Default::default()
                })),
                Call::GitBranches(_) => Ok(Reply::Branches(api::Branches { current: Some("main".into()), local: vec!["main".into(), "dev".into()], remote: vec![] })),
                Call::QuickOpen(_) => Ok(Reply::Files(vec![api::FileMatch { path: "src/main.rs".into(), hits: vec![4, 5] }])),
                _ => Ok(Reply::Done),
            }
        }));
        let root = PathBuf::from("/srv/app");
        let project = Project { root: root.clone(), open: vec![root.join("README.md")], ..Default::default() };
        let ws = api.workspace("w1");
        let (view, cx) = cx.add_window_view(|_, cx| ProjectView::new(BenchId::new(), TabId::new(), &project, Rgb::hex(0xFF8A57), KeeperConn::detached(), Settings::default(), Some(ws), cx));
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.run_until_parked();
        view.update(cx, |v, cx| {
            let names: Vec<String> = v.rows.iter().map(|r| r.name.to_string()).collect();
            assert_eq!(names, ["src", "README.md"]);
            // The file it had open, read from there.
            let text = v.open[0].view().expect("an editor").read(cx).buffer.text();
            assert_eq!(text, "text of README.md\n");
            // Its repository, from its status.
            let git = v.git.as_ref().expect("the Git panel");
            assert_eq!(git.session.repo.root, root);
            assert_eq!(git.session.status.as_ref().unwrap().unstaged().count(), 1);
            assert!(v.remote.as_ref().unwrap().branches.as_ref().is_some_and(|b| b.local.len() == 2));
            // A folder opened in the tree is listed there.
            v.toggle(&root.join("src"), cx);
            v.list_missing(cx);
        });
        cx.run_until_parked();
        view.update(cx, |v, cx| {
            let names: Vec<String> = v.rows.iter().map(|r| r.name.to_string()).collect();
            assert_eq!(names, ["src", "main.rs", "README.md"]);
            // Saving writes the file there, whole.
            let editor = v.open[0].view().unwrap().clone();
            editor.update(cx, |e, _| e.buffer.insert("more "));
            v.save(0, cx);
            // Staging is the workspace's call too.
            v.git_op("Staging…", git::GitOp::Stage(vec!["README.md".into()]), cx);
        });
        cx.run_until_parked();
        let calls = calls.lock().unwrap().clone();
        assert!(calls.iter().any(|c| matches!(c, Call::WriteFile(w) if w.path == "README.md" && w.text == "more text of README.md\n")), "{calls:?}");
        assert!(calls.iter().any(|c| matches!(c, Call::GitStage(g) if g.paths == ["README.md"])), "{calls:?}");
        view.update(cx, |v, cx| {
            assert!(!v.is_dirty(0, cx), "saved");
            // Merging is not among the calls: said so, not done.
            v.branch_op(shed_git::session::BranchOp::Merge("dev".into()), cx);
            assert!(v.git.as_ref().unwrap().error.as_deref().is_some_and(|e| e.contains("remote workspace")));
        });
    }
}

//! A project tab: a folder of code. A header names the folder; on the left,
//! its files as a tree; on the right, the files open in it, each in an
//! editor. Everything follows the disk: files changed by the AI, Git or a
//! build show at once, in the tree and in the editor.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    ClipboardItem, Context, DragMoveEvent, Entity, ExternalPaths, FocusHandle, Focusable, KeyDownEvent, ModifiersChangedEvent, MouseButton,
    MouseDownEvent, MouseMoveEvent, PromptLevel, ScrollStrategy, SharedString, Subscription, Task, UniformListScrollHandle,
    Window, div, prelude::*, px, svg, uniform_list,
};
use shed_model::{BenchId, Project, Rgb, TabId};
use shed_project::{Excluder, Lang, Style, Watch};
use shed_proto::ClientMsg;

use crate::assets::icon;
use shed_client::keeper_conn::KeeperConn;

#[path = "project_git.rs"]
mod git;
use git::{DiffSource, GitState};
#[path = "project_remote.rs"]
mod remote;
#[path = "project_search.rs"]
mod find;
#[path = "project_files.rs"]
mod entries;
#[path = "project_download.rs"]
mod download;
use entries::{Clip, DraggedEntry};
use find::{Popup, ResultsPanel, Scope, ShiftTaps};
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
    pub results: crate::scrollbar::State,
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
#[derive(Clone, Copy, Debug, PartialEq)]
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
    /// The text as last read from or written to the disk (a hash): a
    /// change reported where the text is still this one is no change (the
    /// file renamed or moved, touched).
    disk_hash: Option<u64>,
    highlight: Option<Task<()>>,
    recovery: Option<Task<()>>,
    _sub: Option<Subscription>,
}

impl OpenFile {
    fn new(path: PathBuf, content: Content, lang: Option<&'static Lang>) -> OpenFile {
        OpenFile { path, content, md: None, lang, disk: Disk::Same, restored: false, disk_hash: None, highlight: None, recovery: None, _sub: None }
    }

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
#[derive(Clone, Copy, Debug, PartialEq)]
enum Panel {
    Files,
    Changes,
    History,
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
    /// Revealed before its row was in the tree (another workspace's folders
    /// load later): scrolled to when it comes.
    reveal_later: Option<PathBuf>,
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
    /// The search popup (kept, hidden, once closed).
    find: Option<Popup>,
    /// The search results panel under the editor, while open.
    results: Option<ResultsPanel>,
    panel_height: f32,
    /// The results panel's edge being dragged: where the mouse and the height started.
    panel_resizing: Option<(f32, f32)>,
    /// Shift tapped twice opens the popup.
    shift: ShiftTaps,
    menu: Option<Menu<Self>>,
    notice: Option<String>,
    /// Give the active editor the keyboard at the next render.
    focus_editor: bool,
    panel: Panel,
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
    /// The field renaming a file or folder, in its row, while open.
    renaming: Option<(PathBuf, Entity<LineEditor>, Subscription)>,
    /// A file or folder cut or copied in the tree, to paste.
    clip: Option<Clip>,
    /// The collapsed folder a drag is over, and the wait to open it.
    drag_hover: Option<(PathBuf, Task<()>)>,
    /// Where deleted files go (tests: a folder of their own).
    trash: shed_project::ops::Trash,
    /// The status bar shows who last changed the cursor's line.
    blame_on: bool,
    /// Blame for a file, while it matches the file shown.
    blame: Option<(PathBuf, Vec<shed_git::BlameLine>)>,
    blame_task: Option<(PathBuf, Task<()>)>,
    /// A conflicted file shown three ways: our version and theirs beside it.
    merge_sides: Option<(PathBuf, Entity<TextView>, Entity<TextView>)>,
    /// Another workspace's project: read through the nexus, not the disk.
    remote: Option<Remote>,
    /// A file of another workspace being downloaded.
    download: Option<download::Download>,
    /// Where the last download went, until dismissed.
    downloaded: Option<PathBuf>,
    /// Where another workspace's files are put to be opened (tests: a
    /// folder of their own).
    copies: PathBuf,
    /// Files opened with the system's app (tests: instead of opening them).
    #[cfg(test)]
    opened: Vec<PathBuf>,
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
            reveal_later: None,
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
            find: None,
            results: None,
            panel_height: Self::default_panel_height(),
            panel_resizing: None,
            shift: ShiftTaps::default(),
            menu: None,
            notice: None,
            focus_editor: false,
            panel: Panel::Files,
            tree_width: TREE_WIDTH,
            resizing: None,
            git: None,
            new_link: None,
            new_entry: None,
            renaming: None,
            clip: None,
            drag_hover: None,
            trash: shed_project::ops::Trash::System,
            bars: Bars::default(),
            blame_on: false,
            blame: None,
            blame_task: None,
            merge_sides: None,
            remote: remote.map(|ws| Remote::new(ws, crate::workspace_api::tab(tab))),
            download: None,
            downloaded: None,
            copies: shed_model::paths::runtime_dir().join("opened"),
            #[cfg(test)]
            opened: Vec::new(),
        };
        // The project's folder is the tree's first row, open.
        view.expanded.insert(view.root.clone());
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
        // Saved and spread after this update: applying the settings updates
        // every project view, this one too, which cannot happen inside it.
        if let Some(state) = cx.try_global::<crate::state::AppHandle>().and_then(|h| h.0.upgrade()) {
            cx.defer(move |cx| state.update(cx, |state, cx| state.set_config_value(Some("editor"), "wrap", wrap.into(), cx)));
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
            self.expanded.insert(self.root.clone());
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
                    // An open search, again over the files as listed now.
                    if let Some(p) = &mut this.find {
                        p.names_for = None;
                        p.text = None;
                    }
                    this.refresh_popup(cx);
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
        let hash = text_hash(&text);
        if same {
            self.open[i].disk = Disk::Same;
            self.open[i].disk_hash = Some(hash);
            view.update(cx, |v, _| v.buffer.mark_saved());
        } else if dirty {
            // Still the text it had: nothing changed there (it was moved).
            if self.open[i].disk_hash != Some(hash) {
                self.open[i].disk = Disk::Changed;
            }
        } else {
            self.open[i].disk = Disk::Same;
            self.open[i].disk_hash = Some(hash);
            view.update(cx, |v, cx| v.reload(&text, cx));
        }
    }

    /// The tree's rows: the project's folder first, then (while it is
    /// open) what is in it.
    fn rebuild(&mut self) {
        let root = self.root.clone();
        let name = root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| root.display().to_string());
        let mut rows = vec![Row { path: root.clone(), name: name.into(), depth: 0, dir: true, hidden: false }];
        if self.expanded.contains(&root) {
            self.add_children(&root, 1, &mut rows);
        }
        self.rows = rows;
        if let Some(path) = &self.reveal_later
            && let Some(i) = self.rows.iter().position(|r| &r.path == path)
        {
            self.scroll.scroll_to_item(i, ScrollStrategy::Center);
            self.reveal_later = None;
        }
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
        self.expanded.insert(path.clone());
        self.reveal(&path, cx);
    }

    /// Adds a bookmark to the bench.
    fn bookmark(&self, bookmark: shed_model::Bookmark) {
        self.conn.send_msg(ClientMsg::AddBookmark { bench: self.bench, bookmark });
    }

    /// Opens the folders down to `path` and selects it in the tree. (Another
    /// workspace's folders come later: it is scrolled to once its row is in.)
    fn reveal(&mut self, path: &Path, cx: &mut Context<Self>) {
        for dir in path.ancestors().skip(1) {
            if !dir.starts_with(&self.root) {
                break;
            }
            self.expanded.insert(dir.to_path_buf());
        }
        self.rebuild();
        self.selected = Some(path.to_path_buf());
        match self.selected_index() {
            Some(i) => self.scroll.scroll_to_item(i, ScrollStrategy::Center),
            None => self.reveal_later = Some(path.to_path_buf()),
        }
        cx.notify();
    }

    /// The file open in front shown in Files (Locate, Alt+F1): the folders
    /// down to it opened, it selected and scrolled to. Nothing for a file
    /// outside the project.
    pub fn locate_active(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.active.and_then(|i| self.open.get(i)).map(|f| f.path.clone()) else { return };
        if !path.starts_with(&self.root) || path == self.root {
            self.notice = Some(format!("{} is not in this project's folder", path.display()));
            cx.notify();
            return;
        }
        self.panel = Panel::Files;
        self.reveal(&path, cx);
    }

    fn click_row(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(row) = self.rows.get(index) else { return };
        let (path, dir) = (row.path.clone(), row.dir);
        if self.renaming.as_ref().is_some_and(|(p, ..)| *p == path) {
            return;
        }
        self.selected = Some(path.clone());
        if dir {
            self.toggle(&path, cx);
        } else {
            self.open_file(path, None, true, cx);
        }
        cx.notify();
    }

    fn tree_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let m = &event.keystroke.modifiers;
        let key = event.keystroke.key.as_str();
        // The selected entry's commands (not the project's folder's, but Paste).
        let sec = m.secondary() && !m.shift && !m.alt;
        let entry = self.selected_entry();
        match key {
            "c" | "x" if sec && entry.is_some() => self.clip_selected(key == "x", cx),
            "v" if sec && self.clip.is_some() => self.paste(self.new_entry_folder(), cx),
            "f2" if !m.modified() => match entry {
                Some(path) => self.start_rename(path, window, cx),
                None => return,
            },
            // (On macOS the Finder's Cmd+Backspace too.)
            "delete" if !m.modified() => match entry {
                Some(path) => self.ask_delete(path, window, cx),
                None => return,
            },
            "backspace" if cfg!(target_os = "macos") && m.platform && !m.shift && !m.alt && !m.control => match entry {
                Some(path) => self.ask_delete(path, window, cx),
                None => return,
            },
            "escape" if !m.modified() && self.clip.is_some() => {
                self.clip = None;
                cx.notify();
            }
            _ => return self.tree_move_key(event, cx),
        }
        cx.stop_propagation();
    }

    /// The tree's arrows, Home, End and Enter.
    fn tree_move_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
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

    /// Keys anywhere in the tab: search, close the file.
    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let ks = &event.keystroke;
        let sec = ks.modifiers.secondary();
        match ks.key.as_str() {
            "p" if sec && !ks.modifiers.shift => self.open_popup(Some(Scope::Names), window, cx),
            "f" if sec && ks.modifiers.shift => self.open_popup(None, window, cx),
            // Only outside the editor: there it is the editor's own Find.
            "f" if sec => self.open_popup(None, window, cx),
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

    /// Shift tapped twice, anywhere in the tab (the editor too), opens
    /// the popup in Both, unless `[keys]` binds `"shift shift"` otherwise.
    fn on_modifiers(&mut self, event: &ModifiersChangedEvent, window: &mut Window, cx: &mut Context<Self>) {
        let on = self.settings.keys.get("shift shift").is_none_or(|a| a == "search_everywhere");
        if self.shift.modifiers(event.modifiers, Instant::now()) && on {
            self.open_popup(Some(Scope::Both), window, cx);
        }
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
        let mut file = OpenFile::new(path.clone(), Content::Binary, lang);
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
        file.disk_hash = Some(text_hash(text));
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
                file.disk_hash = Some(text_hash(&text));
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
        if self.open[i].path.starts_with(&self.root) && self.open[i].path != self.root {
            entries.extend([
                MenuEntry::Separator,
                menu::item("Show in Files", move |this: &mut Self, _, cx| {
                    this.active = Some(i);
                    this.locate_active(cx);
                })
                .icon("locate")
                .tip("Opens the folders down to it in the tree and selects it (Alt+F1)"),
            ]);
        }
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
            file.disk_hash = Some(text_hash(&text));
            view.update(cx, |v, cx| v.reload(&text, cx));
        }
        file.disk = Disk::Same;
        file.restored = false;
        shed_project::recovery::remove(&file.path);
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
        // Search is no panel: it opens the search popup.
        let tabs: Vec<(&'static str, &'static str, &'static str, Option<Panel>)> = {
            let mut t = vec![("panel-files", "folder", "Files", Some(Panel::Files)), ("panel-search", "search", "Search", None)];
            if self.git.is_some() {
                t.push(("panel-changes", "branch", "Changes", Some(Panel::Changes)));
                t.push(("panel-history", "history", "History", Some(Panel::History)));
            }
            t
        };
        // Labels as long as the panel has room for them: else only the shown
        // panel's, else none (each name on hover).
        let label_w = |label: &str| 7.2 * z * label.chars().count() as f32;
        let icon_w = 13.0 + 16.0;
        let all: f32 = tabs.iter().map(|(_, _, l, _)| icon_w + 4.0 + label_w(l)).sum();
        let active: f32 = tabs.iter().map(|(_, _, l, p)| icon_w + if *p == Some(self.panel) { 4.0 + label_w(l) } else { 0.0 }).sum();
        // (Files has its "new" button at the right.)
        let room = self.tree_width - if self.panel == Panel::Files { 28.0 } else { 0.0 };
        let labelled = |panel: Option<Panel>| all <= room || (active <= room && panel == Some(self.panel));
        let search_tip = if cfg!(target_os = "macos") { "Search the files' text and names (Cmd+Shift+F, or Shift twice)" } else { "Search the files' text and names (Ctrl+Shift+F, or Shift twice)" };
        let tab = |id: &'static str, glyph: &'static str, label: &'static str, panel: Option<Panel>| {
            let on = panel == Some(self.panel);
            let show = labelled(panel);
            let tip = match (panel, show) {
                (None, _) => Some(search_tip),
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
                    None => this.open_popup(None, window, cx),
                    Some(Panel::History) => this.open_history(None, cx),
                    Some(Panel::Changes) => {
                        this.panel = Panel::Changes;
                        this.git_refresh(cx);
                        cx.notify();
                    }
                    Some(other) => {
                        this.panel = other;
                        cx.notify();
                    }
                }))
            }))
            .when(self.panel == Panel::Files, |d| {
                d.child(div().flex_1())
                    .child(
                        div()
                            .id("files-locate")
                            .flex()
                            .flex_none()
                            .items_center()
                            .px_2()
                            .h_full()
                            .cursor_pointer()
                            .hover(|s| s.bg(hsla(ui.tab_hover)))
                            .tooltip(menu::tooltip("Show the open file in the tree (Alt+F1)"))
                            .on_click(cx.listener(|this, _, _, cx| this.locate_active(cx)))
                            .child(svg().path(icon("locate")).size(px(13.0)).text_color(hsla(ui.text_dim))),
                    )
                    .child(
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

    fn on_resize(&mut self, event: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        if event.pressed_button != Some(MouseButton::Left) {
            self.resizing = None;
            self.panel_resizing = None;
            return;
        }
        if self.panel_resizing.is_some() {
            return self.drag_panel(f32::from(event.position.y), window, cx);
        }
        let Some((x0, w0)) = self.resizing else { return };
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

    /// A row's menu: a file's or folder's, or (with less) the project's
    /// folder's at the top.
    fn row_menu(&self, path: &Path, dir: bool) -> Vec<MenuEntry<Self>> {
        let root = path == self.root;
        let folder = if dir { path.to_path_buf() } else { path.parent().unwrap_or(&self.root).to_path_buf() };
        let relative = path.strip_prefix(&self.root).unwrap_or(path).display().to_string();
        let (full, file, rel) = (path.display().to_string(), path.to_path_buf(), relative.clone());
        let sec = if cfg!(target_os = "macos") { "Cmd" } else { "Ctrl" };
        let mut entries = Vec::new();
        if !dir {
            let open = path.to_path_buf();
            entries.push(menu::item("Open", move |this: &mut Self, _, cx| this.open_path(open.clone(), None, cx)).icon("file"));
            let other = path.to_path_buf();
            entries.push(match self.remote {
                Some(_) => menu::item("Download…", move |this: &mut Self, _, cx| this.ask_download(other.clone(), cx)).icon("download").tip("Save a copy on this computer"),
                None => menu::item("Open with Default App", move |this: &mut Self, _, cx| this.open_with_system(&other, cx))
                    .icon("external")
                    .tip("With the app your system opens this kind of file with"),
            });
        } else if self.remote.is_some() {
            entries.push(menu::disabled("Download…", "files only").icon("download").tip("Folders do not download: download the files in them"));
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
            && !root
            && let Ok(rel) = path.strip_prefix(&git.session.repo.root)
        {
            let (a, b) = (rel.display().to_string(), rel.display().to_string());
            entries.push(menu::item("Show Changes", move |this: &mut Self, _, cx| this.open_diff(a.clone(), DiffSource::Unstaged, cx)).icon("branch"));
            entries.push(menu::item("History", move |this: &mut Self, _, cx| this.open_history(Some(b.clone()), cx)).icon("history"));
        }
        let (in_file, in_dir, into) = (folder.clone(), folder.clone(), folder.clone());
        entries.extend([
            MenuEntry::Separator,
            menu::item("New File…", move |this: &mut Self, window, cx| this.start_new_entry(in_file.clone(), false, window, cx)).icon("plus"),
            menu::item("New Folder…", move |this: &mut Self, window, cx| this.start_new_entry(in_dir.clone(), true, window, cx)).icon("folder"),
            MenuEntry::Separator,
        ]);
        if !root {
            let (cut, copy, twin, renamed) = (path.to_path_buf(), path.to_path_buf(), path.to_path_buf(), path.to_path_buf());
            entries.extend([
                menu::item("Cut", move |this: &mut Self, _, cx| {
                    this.selected = Some(cut.clone());
                    this.clip_selected(true, cx);
                })
                .icon("cut")
                .tip(format!("Paste moves it ({sec}+X)")),
                menu::item("Copy", move |this: &mut Self, _, cx| {
                    this.selected = Some(copy.clone());
                    this.clip_selected(false, cx);
                })
                .icon("copy")
                .tip(format!("Paste makes a copy ({sec}+C)")),
            ]);
            entries.extend(self.paste_item(into, sec));
            entries.extend([
                menu::item("Duplicate", move |this: &mut Self, _, cx| this.duplicate(twin.clone(), cx)).icon("copy").tip("A copy next to it: “name copy”"),
                menu::item("Rename…", move |this: &mut Self, window, cx| this.start_rename(renamed.clone(), window, cx)).icon("pencil").tip("Rename it here (F2)"),
            ]);
        } else {
            entries.extend(self.paste_item(into, sec));
        }
        entries.extend([
            MenuEntry::Separator,
            menu::item("Send to AI", move |this: &mut Self, _, cx| this.send_to_ai(Some(to_ai.clone()), cx)).icon("ai"),
            menu::item("Open Terminal Here", move |this: &mut Self, _, _| this.open_terminal(&folder)).icon("terminal"),
        ]);
        // Another workspace's files are not in this machine's file manager.
        if self.remote.is_none() {
            entries.push(menu::item("Show in File Manager", move |_, _, cx| cx.reveal_path(&file)).icon("folder"));
        }
        entries.extend([MenuEntry::Separator, menu::item("Copy Path", move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(full.clone())))]);
        if root {
            return entries;
        }
        let gone = path.to_path_buf();
        entries.extend([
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
            menu::danger("Delete…", move |this: &mut Self, window, cx| this.ask_delete(gone.clone(), window, cx))
                .icon("trash")
                .tip(if self.remote.is_some() { "To the workspace's trash, after asking (Delete)" } else { "To the trash, after asking (Delete)" }),
        ]);
        entries
    }

    /// Paste, when something was cut or copied: into `into`.
    fn paste_item(&self, into: PathBuf, sec: &str) -> Option<MenuEntry<Self>> {
        let clip = self.clip.as_ref()?;
        let name = clip.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let what = if clip.cut { "moves" } else { "copies" };
        Some(menu::item("Paste", move |this: &mut Self, _, cx| this.paste(into.clone(), cx)).icon("paste").tip(format!("{what} “{name}” here ({sec}+V)")))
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
            menu::item("Open File by Name…", |this: &mut Self, window, cx| this.open_popup(Some(Scope::Names), window, cx)).icon("file"),
            menu::item("Search…", |this: &mut Self, window, cx| this.open_popup(None, window, cx)).icon("search"),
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
        let cut = self.clip.as_ref().filter(|c| c.cut).map(|c| c.path.clone());
        let drop_bg = hsla_alpha(accent, 0.3);
        range
            .filter_map(|i| {
                let row = self.rows.get(i)?;
                let (path, dir) = (row.path.clone(), row.dir);
                let is_root = row.path == self.root;
                let open = dir && self.expanded.contains(&row.path);
                let changed = recent.iter().any(|p| if dir { p.starts_with(&row.path) } else { **p == row.path });
                let dim = row.hidden || cut.as_ref().is_some_and(|c| row.path.starts_with(c));
                let color = if dim { ui.text_dim } else { ui.text };
                let renaming = self.renaming.as_ref().filter(|(p, ..)| *p == row.path).map(|(_, e, _)| e.clone());
                // Where a drop on the row goes: into a folder, else the file's folder.
                let into = if dir { path.clone() } else { path.parent().unwrap_or(&self.root).to_path_buf() };
                // A collapsed folder opens while a drag rests on it.
                let opens = (dir && !open).then(|| path.clone());
                let (into_drop, into_paths, into_style, opens_too) = (into.clone(), into.clone(), into.clone(), opens.clone());
                let menu_path = path.clone();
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
                        this.selected = Some(menu_path.clone());
                        let entries = this.row_menu(&menu_path, dir);
                        this.open_menu(e.position, entries, cx);
                    }))
                    .on_drop(cx.listener(move |this, d: &DraggedEntry, window, cx| this.drop_entry(d.path.clone(), into_drop.clone(), entries::copying(window), cx)))
                    .on_drop(cx.listener(move |this, p: &ExternalPaths, _, cx| this.drop_paths(p.paths().to_vec(), into_paths.clone(), cx)))
                    .on_drag_move::<DraggedEntry>(cx.listener(move |this, e: &DragMoveEvent<DraggedEntry>, _, cx| {
                        if e.bounds.contains(&e.event.position) {
                            this.drag_over_row(opens.clone(), cx);
                        }
                    }))
                    .on_drag_move::<ExternalPaths>(cx.listener(move |this, e: &DragMoveEvent<ExternalPaths>, _, cx| {
                        if e.bounds.contains(&e.event.position) {
                            this.drag_over_row(opens_too.clone(), cx);
                        }
                    }));
                if !is_root && renaming.is_none() {
                    el = el.on_drag(DraggedEntry { path: path.clone(), name: row.name.clone(), dir }, |d, _, _, cx| cx.new(|_| d.clone()));
                }
                el = if selected == Some(i) {
                    el.bg(hsla_alpha(accent, 0.25))
                } else if active.as_ref() == Some(&row.path) {
                    el.bg(hsla_alpha(accent, 0.12))
                } else {
                    el.hover(|s| s.bg(hsla(ui.tab_hover)))
                };
                // The row a drop would go to, while it would do something.
                el = el
                    .drag_over::<DraggedEntry>(move |s, d, window, _| if entries::takes(&d.path, &into_style, entries::copying(window)) { s.bg(drop_bg) } else { s })
                    .drag_over::<ExternalPaths>(move |s, _, _, _| s.bg(drop_bg));
                let chevron = if !dir { "" } else if open { "▾" } else { "▸" };
                let glyph = if dir { "folder" } else { "file" };
                let glyph_color = if dir { ui.ink(accent) } else { ui.text_dim };
                let name = match renaming {
                    Some(editor) => div().flex_1().min_w_0().text_size(px(12.0 * self.z())).child(editor).into_any_element(),
                    None => div().flex_1().min_w_0().truncate().child(row.name.clone()).into_any_element(),
                };
                Some(
                    el.child(div().w(px(10.0)).flex_none().text_color(hsla(ui.text_dim)).child(chevron))
                        .child(svg().path(icon(glyph)).size(px(14.0)).flex_none().text_color(hsla(glyph_color)))
                        .child(name)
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
            .child(button("project-open", "file", "Open File").tooltip(menu::tooltip(if cfg!(target_os = "macos") { "Open a file by name (Cmd+P)" } else { "Open a file by name (Ctrl+P)" })).on_click(cx.listener(|this, _, window, cx| this.open_popup(Some(Scope::Names), window, cx))))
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
                    .tooltip(menu::tooltip("More: new file or folder, add a link, open a file by name, search, refresh"))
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
        let actions = self.active.and_then(|i| self.open.get(i)).filter(|f| matches!(f.content, Content::Binary | Content::TooLarge(_) | Content::Picture(None, _))).map(|f| f.path.clone());
        let actions = actions.map(|path| self.cannot_show_actions(&path, ui, cx));
        let empty = move |label: String| {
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
                .children(actions)
                .into_any_element()
        };
        let Some(file) = self.active.and_then(|i| self.open.get(i)) else {
            return empty(if cfg!(target_os = "macos") { "Open a file from the tree, or by name with Cmd+P; search with Cmd+F or Shift twice" } else { "Open a file from the tree, or by name with Ctrl+P; search with Ctrl+F or Shift twice" }.into());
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
            Content::Binary => empty(format!("{} cannot be shown here: it is not text", file.name())),
            Content::TooLarge(size) => empty(format!("{} is too large to show here ({} MB)", file.name(), size / (1024 * 1024))),
            Content::Loading => empty(format!("Reading {}…", file.name())),
            Content::Unreadable(why) => empty(why.clone()),
        }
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

/// A hash of a file's text, to tell whether it is still what it was.
fn text_hash(text: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut h);
    h.finish()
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
        let field_open = self.new_link.is_some() || self.new_entry.is_some() || self.renaming.is_some() || self.popup_shown() || self.git.as_ref().is_some_and(|g| g.has_field());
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
        if std::mem::take(&mut self.focus_editor) && !self.popup_shown() {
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
            .children(self.render_download(&ui, cx))
            .child(div().flex_1().min_h_0().child(self.render_content(&ui, cx)))
            .children(self.render_status(&ui, cx));
        div()
            .key_context("Project")
            .on_key_down(cx.listener(Self::on_key))
            // Any key or click between two taps of Shift: no double tap.
            .capture_key_down(cx.listener(|this, _: &KeyDownEvent, _, _| this.shift.other()))
            .capture_any_mouse_down(cx.listener(|this, _: &MouseDownEvent, _, _| this.shift.other()))
            .on_modifiers_changed(cx.listener(Self::on_modifiers))
            .on_action(cx.listener(|this, _: &crate::actions::SearchEverywhere, window, cx| this.open_popup(Some(Scope::Both), window, cx)))
            .on_action(cx.listener(|this, _: &crate::actions::LocateFile, _, cx| this.locate_active(cx)))
            .on_mouse_move(cx.listener(Self::on_resize))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, _| {
                this.resizing = None;
                this.panel_resizing = None;
            }))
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
                                Panel::Files => div()
                                    .flex_1()
                                    .min_h_0()
                                    .flex()
                                    .flex_col()
                                    .children(self.render_new_entry(&ui))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_h_0()
                                            .track_focus(&self.tree_focus)
                                            .on_key_down(cx.listener(Self::tree_key))
                                            // F2 (bound to renaming the tab) renames the selected entry here.
                                            .on_action(cx.listener(|this, _: &crate::actions::RenameTab, window, cx| match this.selected_entry() {
                                                Some(path) => this.start_rename(path, window, cx),
                                                None => cx.propagate(),
                                            }))
                                            // Below the rows: into the project's folder.
                                            .on_drop(cx.listener(|this, d: &DraggedEntry, window, cx| this.drop_entry(d.path.clone(), this.root.clone(), entries::copying(window), cx)))
                                            .on_drop(cx.listener(|this, p: &ExternalPaths, _, cx| this.drop_paths(p.paths().to_vec(), this.root.clone(), cx)))
                                            .child(tree),
                                    ),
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
            .children(self.render_results(&ui, cx))
            .children(self.render_popup(&ui, cx))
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

    /// Locate (Alt+F1, the Files header's button, Show in Files): the open
    /// file shown in the tree, the folders down to it opened.
    #[gpui::test]
    fn the_open_file_is_located_in_the_tree(cx: &mut gpui::TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        std::fs::create_dir_all(root.join("src/ui/widgets")).unwrap();
        std::fs::write(root.join("src/ui/widgets/button.rs"), "fn main() {}\n").unwrap();
        std::fs::write(root.join("README.md"), "hi\n").unwrap();
        cx.update(|cx| {
            crate::theme::set_ui_scale(1.0);
            cx.set_global(crate::prompt::CurrentUi(UiColors::default()));
        });
        let project = Project { root: root.clone(), ..Default::default() };
        let (view, cx) = cx.add_window_view(|_, cx| ProjectView::new(BenchId::new(), TabId::new(), &project, Rgb::hex(0xFF8A57), KeeperConn::detached(), Settings::default(), None, cx));
        view.update(cx, |v, cx| {
            let file = root.join("src/ui/widgets/button.rs");
            v.open_path(file.clone(), None, cx);
            // Folded back, another panel shown.
            v.expanded.retain(|d| d == &root);
            v.rebuild();
            v.panel = Panel::Changes;
            v.locate_active(cx);
            assert_eq!(v.panel, Panel::Files);
            for d in ["src", "src/ui", "src/ui/widgets"] {
                assert!(v.expanded.contains(&root.join(d)), "{d} opened");
            }
            assert_eq!(v.selected.as_deref(), Some(file.as_path()));
            assert!(v.rows.iter().any(|r| r.path == file), "its row is in the tree");
            // From a file tab's menu, for another open file.
            v.open_path(root.join("README.md"), None, cx);
            let i = v.open.iter().position(|f| f.path == file).unwrap();
            let labels: Vec<String> = v.file_menu(i).iter().filter_map(|e| if let MenuEntry::Item { label, .. } = e { Some(label.to_string()) } else { None }).collect();
            assert!(labels.contains(&"Show in Files".to_string()), "{labels:?}");
        });
    }

    /// Wrap (and the other toggles that are settings) saved from inside the
    /// view: applying the settings updates every project view, this one too,
    /// so it happens after the view's own update, not inside it (it panicked).
    #[gpui::test]
    fn wrap_is_saved_without_updating_the_view_twice(cx: &mut gpui::TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        // SAFETY: this test's own temp folder; nothing else here reads the real one.
        unsafe { std::env::set_var("XDG_CONFIG_HOME", dir.path().join("config")) };
        let root = dir.path().join("p");
        std::fs::create_dir_all(&root).unwrap();
        cx.update(|cx| {
            crate::theme::set_ui_scale(1.0);
            cx.set_global(crate::prompt::CurrentUi(UiColors::default()));
        });
        let state = cx.new(|_| crate::state::AppState::new(KeeperConn::detached(), Settings::default()));
        cx.update(|cx| cx.set_global(crate::state::AppHandle(state.downgrade())));
        let project = Project { root: root.clone(), ..Default::default() };
        let tab = TabId::new();
        let (view, cx) = cx.add_window_view(|_, cx| ProjectView::new(BenchId::new(), tab, &project, Rgb::hex(0xFF8A57), KeeperConn::detached(), Settings::default(), None, cx));
        state.update(cx, |s, _| {
            s.projects.insert(tab, view.clone());
        });
        view.update(cx, |v, cx| v.set_wrap(true, cx));
        cx.run_until_parked();
        let saved = std::fs::read_to_string(shed_model::config::Config::path()).unwrap();
        assert!(saved.contains("wrap = true"), "{saved}");
        assert!(view.read_with(cx, |v, _| v.settings.config.editor.wrap));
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
            assert_eq!(labels(v, 3), ["Close", "Close Others", "Close All", "Show in Files", "Copy Path"], "nothing to the right of the last");
            // To the right of b.
            v.close_files(|j| j > 1, window, cx);
            assert_eq!(names(v), ["a.txt", "b.txt"]);
            // Others than b.
            v.activate(1, cx);
            v.close_files(|j| j != 1, window, cx);
            assert_eq!(names(v), ["b.txt"]);
            assert_eq!(v.active, Some(0));
            assert_eq!(labels(v, 0), ["Close", "Close All", "Show in Files", "Copy Path"], "one file: no others");
            v.close_files(|_| true, window, cx);
            assert!(v.open.is_empty() && v.active.is_none());
        });
    }

    /// A project of a few files and folders, its view in a window; deleted
    /// files go to a folder of the test's own, never the real trash.
    fn files_project(cx: &mut gpui::TestAppContext) -> (tempfile::TempDir, PathBuf, Entity<ProjectView>, &mut gpui::VisualTestContext) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("app");
        std::fs::create_dir_all(root.join("src/inner")).unwrap();
        std::fs::create_dir_all(root.join("docs")).unwrap();
        std::fs::write(root.join("src/main.rs"), "fn main() {}\n").unwrap();
        std::fs::write(root.join("src/lib.rs"), "pub fn lib() {}\n").unwrap();
        std::fs::write(root.join("src/inner/deep.rs"), "// deep\n").unwrap();
        std::fs::write(root.join("docs/a.txt"), "a\n").unwrap();
        std::fs::write(root.join("docs/b.txt"), "b\n").unwrap();
        std::fs::write(root.join("a.txt"), "top\n").unwrap();
        cx.update(|cx| {
            crate::theme::set_ui_scale(1.0);
            cx.set_global(crate::prompt::CurrentUi(UiColors::default()));
        });
        let project = Project { root: root.clone(), ..Default::default() };
        let trash = dir.path().join("trash");
        let (view, cx) = cx.add_window_view(|_, cx| {
            let mut v = ProjectView::new(BenchId::new(), TabId::new(), &project, Rgb::hex(0xFF8A57), KeeperConn::detached(), Settings::default(), None, cx);
            v.trash = shed_project::ops::Trash::Folder(trash);
            v
        });
        cx.run_until_parked();
        (dir, root, view, cx)
    }

    fn row_names(v: &ProjectView) -> Vec<String> {
        v.rows.iter().map(|r| format!("{}{}", "  ".repeat(r.depth), r.name)).collect()
    }

    fn menu_labels(entries: &[MenuEntry<ProjectView>]) -> Vec<String> {
        entries.iter().filter_map(|e| if let MenuEntry::Item { label, .. } = e { Some(label.to_string()) } else { None }).collect()
    }

    /// The tree starts at the project's folder: its menu makes new files
    /// there, and the keys reach it.
    #[gpui::test]
    fn the_tree_starts_at_the_projects_folder(cx: &mut gpui::TestAppContext) {
        let (_dir, root, view, cx) = files_project(cx);
        view.read_with(cx, |v, _| {
            assert_eq!(row_names(v), ["app", "  docs", "  src", "  a.txt"]);
            let labels = menu_labels(&v.row_menu(&root, true));
            for wanted in ["New File…", "New Folder…", "Open Terminal Here", "Show in File Manager", "Copy Path"] {
                assert!(labels.iter().any(|l| l == wanted), "{wanted} in {labels:?}");
            }
            for not in ["Rename…", "Delete…", "Exclude from Project", "Cut", "Copy", "Duplicate", "Paste", "Copy Relative Path"] {
                assert!(!labels.iter().any(|l| l == not), "no {not} in {labels:?}");
            }
            let labels = menu_labels(&v.row_menu(&root.join("a.txt"), false));
            for wanted in ["Cut", "Copy", "Duplicate", "Rename…", "Delete…", "Copy Path", "Copy Relative Path"] {
                assert!(labels.iter().any(|l| l == wanted), "{wanted} in {labels:?}");
            }
            assert!(!labels.iter().any(|l| l == "Paste"), "nothing to paste yet");
        });
        // Home goes to it; Left from a top-level entry too.
        view.update_in(cx, |v, window, cx| window.focus(&v.tree_focus, cx));
        cx.simulate_keystrokes("end");
        assert_eq!(view.read_with(cx, |v, _| v.selected.clone()), Some(root.join("a.txt")));
        cx.simulate_keystrokes("left");
        assert_eq!(view.read_with(cx, |v, _| v.selected.clone()), Some(root.clone()));
        cx.simulate_keystrokes("down home");
        assert_eq!(view.read_with(cx, |v, _| v.selected.clone()), Some(root.clone()));
        // New File… from its menu: in the project's folder.
        view.update_in(cx, |v, window, cx| v.start_new_entry(v.new_entry_folder(), false, window, cx));
        cx.simulate_input("notes.md");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert!(root.join("notes.md").is_file());
        // F2 and Delete leave the project's folder alone.
        view.update_in(cx, |v, window, cx| {
            v.selected = Some(root.clone());
            window.focus(&v.tree_focus, cx);
        });
        cx.simulate_keystrokes("f2 delete");
        assert!(view.read_with(cx, |v, _| v.renaming.is_none()) && cx.pending_prompt().is_none());
        // Enter collapses it, and opens it again.
        cx.simulate_keystrokes("enter");
        assert_eq!(view.read_with(cx, |v, _| row_names(v)), ["app"]);
        cx.simulate_keystrokes("enter");
        assert_eq!(view.read_with(cx, |v, _| v.rows.len()), 5);
    }

    /// F2 renames in the row, the name before its extension selected; an
    /// open file follows with its unsaved edits; a name taken or with a
    /// slash is refused.
    #[gpui::test]
    fn renaming_in_the_tree(cx: &mut gpui::TestAppContext) {
        let (_dir, root, view, cx) = files_project(cx);
        view.update(cx, |v, cx| {
            v.toggle(&root.join("src"), cx);
            v.open_path(root.join("src/main.rs"), None, cx);
            v.open[0].view().unwrap().update(cx, |e, _| e.buffer.insert("// mine\n"));
        });
        view.update_in(cx, |v, window, cx| {
            v.selected = Some(root.join("src/main.rs"));
            window.focus(&v.tree_focus, cx);
        });
        cx.simulate_keystrokes("f2");
        assert!(view.read_with(cx, |v, _| v.renaming.as_ref().is_some_and(|(p, ..)| *p == root.join("src/main.rs"))));
        // Typing replaces "main", keeping ".rs".
        cx.simulate_input("app");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert!(root.join("src/app.rs").is_file() && !root.join("src/main.rs").exists());
        view.read_with(cx, |v, cx| {
            assert!(v.renaming.is_none());
            assert_eq!(v.selected, Some(root.join("src/app.rs")));
            assert!(v.expanded.contains(&root.join("src")));
            let file = &v.open[0];
            assert_eq!(file.path, root.join("src/app.rs"));
            let b = &file.view().unwrap().read(cx).buffer;
            assert!(b.is_dirty());
            assert_eq!(b.text(), "// mine\nfn main() {}\n");
            assert!(v.files.contains(&PathBuf::from("src/app.rs")) && !v.files.contains(&PathBuf::from("src/main.rs")));
        });
        // The move reported by the disk is no change to the edited file.
        view.update(cx, |v, cx| v.on_disk_change(vec![root.join("src/app.rs")], cx));
        assert!(view.read_with(cx, |v, _| v.open[0].disk == Disk::Same));
        // Taken, or with a slash: refused, nothing changes.
        view.update(cx, |v, cx| {
            v.rename(&root.join("src/lib.rs"), "app.rs", cx);
            assert!(v.notice.as_deref().is_some_and(|n| n.contains("there already")), "{:?}", v.notice);
            v.rename(&root.join("src/lib.rs"), "x/y.rs", cx);
            assert!(v.notice.as_deref().is_some_and(|n| n.contains("slashes")), "{:?}", v.notice);
        });
        assert_eq!(std::fs::read_to_string(root.join("src/lib.rs")).unwrap(), "pub fn lib() {}\n");
        assert_eq!(std::fs::read_to_string(root.join("src/app.rs")).unwrap(), "fn main() {}\n");
        // A folder renamed: what was open in it stays open.
        view.update(cx, |v, cx| {
            v.toggle(&root.join("src/inner"), cx);
            v.rename(&root.join("src"), "code", cx);
            assert!(v.expanded.contains(&root.join("code/inner")), "{:?}", v.expanded);
            assert_eq!(v.open[0].path, root.join("code/app.rs"));
        });
        assert!(root.join("code/inner/deep.rs").is_file());
    }

    /// Delete asks, then moves to the trash: open files of it close, those
    /// with unsaved edits stay, marked deleted.
    #[gpui::test]
    fn deleting_moves_to_the_trash(cx: &mut gpui::TestAppContext) {
        let (dir, root, view, cx) = files_project(cx);
        view.update(cx, |v, cx| {
            v.open_path(root.join("docs/a.txt"), None, cx);
            v.open_path(root.join("docs/b.txt"), None, cx);
            v.open[1].view().unwrap().update(cx, |e, _| e.buffer.insert("edit "));
        });
        view.update_in(cx, |v, window, cx| v.ask_delete(root.join("docs"), window, cx));
        let (message, _) = cx.pending_prompt().expect("asks first");
        assert_eq!(message, "Move the folder “docs” and everything in it to the trash?");
        cx.simulate_prompt_answer("Move to Trash");
        cx.run_until_parked();
        assert!(!root.join("docs").exists());
        let trashed: Vec<PathBuf> = std::fs::read_dir(dir.path().join("trash")).unwrap().map(|e| e.unwrap().path()).collect();
        assert_eq!(trashed.len(), 1);
        assert!(trashed[0].join("b.txt").is_file(), "kept in the trash");
        view.read_with(cx, |v, _| {
            assert_eq!(v.open.len(), 1);
            assert_eq!((v.open[0].path.clone(), v.open[0].disk), (root.join("docs/b.txt"), Disk::Deleted));
            assert_eq!(row_names(v), ["app", "  src", "  a.txt"]);
        });
        // The Delete key, Cancel: nothing.
        view.update_in(cx, |v, window, cx| {
            v.selected = Some(root.join("a.txt"));
            window.focus(&v.tree_focus, cx);
        });
        cx.simulate_keystrokes("delete");
        assert_eq!(cx.pending_prompt().map(|p| p.0).as_deref(), Some("Move “a.txt” to the trash?"));
        cx.simulate_prompt_answer("Cancel");
        cx.run_until_parked();
        assert!(root.join("a.txt").is_file());
    }

    /// Duplicate, Cut, Copy and Paste: copies named as copies, never into
    /// itself.
    #[gpui::test]
    fn duplicating_cutting_copying_and_pasting(cx: &mut gpui::TestAppContext) {
        let (_dir, root, view, cx) = files_project(cx);
        view.update(cx, |v, cx| {
            v.duplicate(root.join("a.txt"), cx);
            v.duplicate(root.join("a.txt"), cx);
            v.duplicate(root.join("src"), cx);
        });
        assert_eq!(std::fs::read_to_string(root.join("a copy.txt")).unwrap(), "top\n");
        assert!(root.join("a copy 2.txt").is_file());
        assert!(root.join("src copy/inner/deep.rs").is_file());
        // Ctrl+C on a file, Ctrl+V on a folder: in it; again: a copy's name.
        view.update_in(cx, |v, window, cx| {
            v.selected = Some(root.join("a.txt"));
            window.focus(&v.tree_focus, cx);
        });
        cx.simulate_keystrokes("secondary-c");
        view.update(cx, |v, _| v.selected = Some(root.join("docs")));
        cx.simulate_keystrokes("secondary-v");
        view.update(cx, |v, _| v.selected = Some(root.join("docs/a.txt")));
        cx.simulate_keystrokes("secondary-v");
        assert!(root.join("docs/a.txt").is_file() && root.join("docs/a copy.txt").is_file());
        assert!(root.join("a.txt").is_file(), "copied, not moved");
        // A folder pasted into itself: refused.
        view.update(cx, |v, _| v.selected = Some(root.join("src")));
        cx.simulate_keystrokes("secondary-c");
        view.update(cx, |v, _| v.selected = Some(root.join("src/inner")));
        cx.simulate_keystrokes("secondary-v");
        assert!(!root.join("src/inner/src").exists());
        assert!(view.read_with(cx, |v, _| v.notice.as_deref().is_some_and(|n| n.contains("into itself"))));
        // Ctrl+X moves on paste, and is pasted once.
        view.update(cx, |v, _| v.selected = Some(root.join("src/lib.rs")));
        cx.simulate_keystrokes("secondary-x");
        assert!(view.read_with(cx, |v, _| v.clip.as_ref().is_some_and(|c| c.cut)));
        view.update(cx, |v, _| v.selected = Some(root.join("docs")));
        cx.simulate_keystrokes("secondary-v");
        assert!(root.join("docs/lib.rs").is_file() && !root.join("src/lib.rs").exists());
        assert!(view.read_with(cx, |v, _| v.clip.is_none()));
    }

    /// Dropping a tree entry on a folder moves it (copies it, with the
    /// modifier); never into itself; files from elsewhere are copied in.
    #[gpui::test]
    fn dropping_moves_and_copies(cx: &mut gpui::TestAppContext) {
        let (dir, root, view, cx) = files_project(cx);
        let outside = dir.path().join("elsewhere.txt");
        std::fs::write(&outside, "from the file manager").unwrap();
        view.update(cx, |v, cx| {
            v.toggle(&root.join("src"), cx);
            v.toggle(&root.join("src/inner"), cx);
            v.open_path(root.join("src/inner/deep.rs"), None, cx);
            // A folder into a folder of its own: refused.
            v.drop_entry(root.join("src"), root.join("src/inner"), false, cx);
            assert!(v.notice.as_deref().is_some_and(|n| n.contains("into itself")));
            assert!(!entries::takes(&root.join("src"), &root.join("src/inner"), false));
            // Where it is already: nothing.
            assert!(!entries::takes(&root.join("src/main.rs"), &root.join("src"), false));
            v.drop_entry(root.join("src/main.rs"), root.join("src"), false, cx);
            assert!(root.join("src/main.rs").is_file());
            // Moved, with what is open and expanded in it.
            v.drop_entry(root.join("src"), root.join("docs"), false, cx);
            assert!(root.join("docs/src/inner/deep.rs").is_file() && !root.join("src").exists());
            assert!(v.expanded.contains(&root.join("docs/src/inner")));
            assert_eq!(v.open[0].path, root.join("docs/src/inner/deep.rs"));
            // Copied (the modifier held), a name taken: kept both.
            v.drop_entry(root.join("a.txt"), root.join("docs"), true, cx);
            v.drop_entry(root.join("docs/a.txt"), root.join("docs"), true, cx);
            assert!(root.join("a.txt").is_file() && root.join("docs/a copy.txt").is_file());
            // Moved onto a name taken: kept both too.
            v.drop_entry(root.join("a.txt"), root.join("docs"), false, cx);
            assert!(!root.join("a.txt").exists() && root.join("docs/a copy 2.txt").is_file());
            // From the file manager: copied in.
            v.drop_paths(vec![outside.clone()], root.clone(), cx);
            assert_eq!(std::fs::read_to_string(root.join("elsewhere.txt")).unwrap(), "from the file manager");
            assert!(outside.is_file());
        });
    }

    /// A project of a few files, its view in a window, its files listed.
    fn search_project(cx: &mut gpui::TestAppContext) -> (tempfile::TempDir, Entity<ProjectView>, &mut gpui::VisualTestContext) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        std::fs::create_dir(root.join("src")).unwrap();
        std::fs::write(root.join("src/main.rs"), "fn main() {\n    let needle = 1;\n    println!(\"{needle}\");\n}\n").unwrap();
        std::fs::write(root.join("src/lib.rs"), "pub fn needle() {}\n").unwrap();
        std::fs::write(root.join("needles.txt"), "no match in here\n").unwrap();
        cx.update(|cx| {
            crate::theme::set_ui_scale(1.0);
            cx.set_global(crate::prompt::CurrentUi(UiColors::default()));
        });
        let project = Project { root: root.clone(), ..Default::default() };
        let (view, cx) = cx.add_window_view(|_, cx| ProjectView::new(BenchId::new(), TabId::new(), &project, Rgb::hex(0xFF8A57), KeeperConn::detached(), Settings::default(), None, cx));
        settle(cx);
        assert_eq!(view.read_with(cx, |v, _| v.files.len()), 3);
        (dir, view, cx)
    }

    /// Past the search's pause after typing, everything done.
    fn settle(cx: &mut gpui::VisualTestContext) {
        cx.executor().advance_clock(Duration::from_millis(500));
        cx.run_until_parked();
    }

    fn popup_scope(view: &Entity<ProjectView>, cx: &mut gpui::VisualTestContext) -> Option<Scope> {
        view.read_with(cx, |v, _| v.find.as_ref().filter(|p| p.shown).map(|p| p.scope))
    }

    /// Ctrl+F opens the search popup outside the editor and is the editor's
    /// own Find in it; Ctrl+Shift+F, Ctrl+P and Shift twice open it anywhere.
    #[gpui::test]
    fn the_search_popup_opens_by_its_keys(cx: &mut gpui::TestAppContext) {
        let (dir, view, cx) = search_project(cx);
        let root = dir.path().to_path_buf();
        // The tree has the keyboard: Ctrl+F searches the project.
        view.update_in(cx, |v, window, cx| window.focus(&v.tree_focus, cx));
        cx.simulate_keystrokes("secondary-f");
        assert_eq!(popup_scope(&view, cx), Some(Scope::Text));
        cx.simulate_keystrokes("escape");
        assert_eq!(popup_scope(&view, cx), None);
        // In the editor, Ctrl+F is its Find.
        view.update(cx, |v, cx| v.open_path(root.join("src/main.rs"), None, cx));
        cx.run_until_parked();
        let editor = view.read_with(cx, |v, _| v.open[0].view().unwrap().clone());
        view.update_in(cx, |v, window, cx| window.focus(&v.focus_target(cx), cx));
        cx.simulate_keystrokes("secondary-f");
        assert_eq!(popup_scope(&view, cx), None);
        assert!(editor.read_with(cx, |e, _| e.finding()), "the editor's find bar");
        cx.simulate_keystrokes("escape");
        // Ctrl+Shift+F and Ctrl+P, from the editor too.
        view.update_in(cx, |v, window, cx| window.focus(&v.focus_target(cx), cx));
        cx.simulate_keystrokes("secondary-shift-f");
        assert_eq!(popup_scope(&view, cx), Some(Scope::Text));
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        cx.simulate_keystrokes("secondary-p");
        assert_eq!(popup_scope(&view, cx), Some(Scope::Names));
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        // Shift twice: Both.
        let (shift, none) = (gpui::Modifiers::shift(), gpui::Modifiers::default());
        for m in [shift, none, shift, none] {
            cx.simulate_modifiers_change(m);
        }
        assert_eq!(popup_scope(&view, cx), Some(Scope::Both));
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        // Not when Shift types a capital, nor with a key between the taps.
        view.update_in(cx, |v, window, cx| window.focus(&v.focus_target(cx), cx));
        cx.simulate_modifiers_change(shift);
        cx.simulate_modifiers_change(none);
        cx.simulate_modifiers_change(shift);
        cx.simulate_keystrokes("shift-a");
        cx.simulate_modifiers_change(none);
        assert_eq!(popup_scope(&view, cx), None);
        cx.simulate_modifiers_change(shift);
        cx.simulate_modifiers_change(none);
        cx.simulate_keystrokes("x");
        cx.simulate_modifiers_change(shift);
        cx.simulate_modifiers_change(none);
        assert_eq!(popup_scope(&view, cx), None);
        // Turned off in [keys]: Shift twice does nothing.
        view.update(cx, |v, _| {
            v.settings.keys.insert("shift shift".into(), "none".into());
        });
        for m in [shift, none, shift, none] {
            cx.simulate_modifiers_change(m);
        }
        assert_eq!(popup_scope(&view, cx), None);
    }

    /// Both lists names first, then text by file; Tab goes through the
    /// scopes; Enter opens the file at the match, selected. Reopened, the
    /// popup has its last query and scope.
    #[gpui::test]
    fn the_search_popup_finds_names_and_text(cx: &mut gpui::TestAppContext) {
        let (dir, view, cx) = search_project(cx);
        let root = dir.path().to_path_buf();
        view.update_in(cx, |v, window, cx| {
            window.focus(&v.tree_focus, cx);
            v.open_popup(Some(Scope::Both), window, cx);
        });
        cx.simulate_input("needle");
        settle(cx);
        let items = view.read_with(cx, |v, _| v.find.as_ref().unwrap().items.clone());
        assert_eq!(items.first(), Some(&find::Item::Section(Scope::Names)));
        assert!(items.contains(&find::Item::Section(Scope::Text)));
        let last_name = items.iter().rposition(|i| matches!(i, find::Item::Name(_))).unwrap();
        let first_text = items.iter().position(|i| matches!(i, find::Item::File(_) | find::Item::Hit(..))).unwrap();
        assert!(last_name < first_text, "names first: {items:?}");
        view.read_with(cx, |v, _| {
            let p = v.find.as_ref().unwrap();
            assert_eq!(p.names[0].0, PathBuf::from("needles.txt"));
            let text = p.text.as_ref().unwrap();
            assert_eq!(text.results.iter().map(|r| r.path.clone()).collect::<Vec<_>>(), [PathBuf::from("src/lib.rs"), PathBuf::from("src/main.rs")]);
            assert_eq!(p.items[p.selected], find::Item::Name(0), "the first name selected");
        });
        // Tab: Text (only text), File Names (only names), Both again.
        cx.simulate_keystrokes("tab");
        view.read_with(cx, |v, _| {
            let p = v.find.as_ref().unwrap();
            assert_eq!(p.scope, Scope::Text);
            assert!(p.items.iter().all(|i| matches!(i, find::Item::File(_) | find::Item::Hit(..))));
        });
        cx.simulate_keystrokes("tab");
        view.read_with(cx, |v, _| {
            let p = v.find.as_ref().unwrap();
            assert_eq!(p.scope, Scope::Names);
            assert!(p.items.iter().all(|i| matches!(i, find::Item::Name(_))));
        });
        cx.simulate_keystrokes("shift-tab");
        settle(cx);
        // In Text, down to main.rs's first line, and open it there.
        let (main_hit, selected) = view.read_with(cx, |v, _| {
            let p = v.find.as_ref().unwrap();
            assert_eq!(p.scope, Scope::Text);
            (p.items.iter().position(|i| *i == find::Item::Hit(1, 0)).unwrap(), p.selected)
        });
        for _ in selected..main_hit {
            cx.simulate_keystrokes("down");
        }
        settle(cx);
        view.read_with(cx, |v, _| {
            let pv = v.find.as_ref().unwrap().preview.as_ref().expect("a preview");
            assert_eq!(pv.line, 1);
            assert!(pv.lines.iter().any(|(l, _)| l.contains("let needle = 1;")));
        });
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert_eq!(popup_scope(&view, cx), None);
        view.read_with(cx, |v, cx| {
            let file = &v.open[v.active.unwrap()];
            assert_eq!(file.path, root.join("src/main.rs"));
            let b = &file.view().unwrap().read(cx).buffer;
            assert_eq!(b.selected_text(), "needle");
            assert_eq!(b.line_col(b.selection().head).0, 1);
        });
        // Reopened (Ctrl+Shift+F): Text, the query kept.
        view.update_in(cx, |v, window, cx| window.focus(&v.tree_focus, cx));
        cx.simulate_keystrokes("secondary-shift-f");
        view.read_with(cx, |v, cx| {
            let p = v.find.as_ref().unwrap();
            assert_eq!(p.scope, Scope::Text);
            assert_eq!(p.query.read(cx).text(), "needle");
        });
    }

    /// Open in Panel moves the results under the editor; they stay while
    /// files are opened, open lines from there, and search again on Refresh.
    #[gpui::test]
    fn search_results_move_to_the_panel(cx: &mut gpui::TestAppContext) {
        let (dir, view, cx) = search_project(cx);
        let root = dir.path().to_path_buf();
        view.update_in(cx, |v, window, cx| {
            window.focus(&v.tree_focus, cx);
            v.open_popup(Some(Scope::Text), window, cx);
        });
        cx.simulate_input("needle");
        settle(cx);
        cx.simulate_keystrokes("secondary-enter");
        cx.run_until_parked();
        assert_eq!(popup_scope(&view, cx), None);
        let rows = view.read_with(cx, |v, _| v.results.as_ref().expect("the panel").run.rows.len());
        assert_eq!(rows, 2 + 1 + 2, "two files, their lines");
        // Opening files elsewhere leaves it.
        view.update(cx, |v, cx| {
            v.open_path(root.join("needles.txt"), None, cx);
            v.open_path(root.join("src/lib.rs"), None, cx);
        });
        cx.run_until_parked();
        // A line of main.rs, from the panel.
        view.update(cx, |v, cx| {
            let i = v.results.as_ref().unwrap().run.rows.iter().position(|r| *r == (1, Some(1))).unwrap();
            v.open_panel_row(i, cx);
        });
        cx.run_until_parked();
        view.read_with(cx, |v, cx| {
            let file = &v.open[v.active.unwrap()];
            assert_eq!(file.path, root.join("src/main.rs"));
            let b = &file.view().unwrap().read(cx).buffer;
            assert_eq!(b.line_col(b.selection().head).0, 2);
            assert_eq!(b.selected_text(), "needle");
            assert!(v.results.is_some());
        });
        // Refresh: the files as they are now.
        std::fs::write(root.join("needles.txt"), "a needle after all\n").unwrap();
        view.update(cx, |v, cx| v.refresh_panel(cx));
        settle(cx);
        view.read_with(cx, |v, _| assert_eq!(v.results.as_ref().unwrap().run.results.len(), 3));
        view.update(cx, |v, cx| v.close_panel(cx));
        assert!(view.read_with(cx, |v, _| v.results.is_none()));
    }

    /// Replace All asks first, and leaves files with unsaved edits alone.
    #[gpui::test]
    fn replace_all_asks_and_skips_unsaved_files(cx: &mut gpui::TestAppContext) {
        let (dir, view, cx) = search_project(cx);
        let root = dir.path().to_path_buf();
        view.update_in(cx, |v, window, cx| {
            v.open_path(root.join("src/lib.rs"), None, cx);
            v.open[0].view().unwrap().update(cx, |e, _| e.buffer.insert("// mine\n"));
            window.focus(&v.tree_focus, cx);
            v.open_popup(Some(Scope::Text), window, cx);
        });
        cx.simulate_input("needle");
        settle(cx);
        cx.simulate_keystrokes("secondary-h");
        cx.simulate_input("pin");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        let (message, _) = cx.pending_prompt().expect("asks first");
        assert_eq!(message, "Replace 3 matches in 2 files?");
        cx.simulate_prompt_answer("Replace All");
        settle(cx);
        assert_eq!(std::fs::read_to_string(root.join("src/main.rs")).unwrap(), "fn main() {\n    let pin = 1;\n    println!(\"{pin}\");\n}\n");
        assert_eq!(std::fs::read_to_string(root.join("src/lib.rs")).unwrap(), "pub fn needle() {}\n", "unsaved edits: skipped");
        view.read_with(cx, |v, _| {
            assert!(v.notice.as_deref().is_some_and(|n| n.contains("lib.rs")));
            // Searched again: only what was skipped is left.
            let text = v.find.as_ref().unwrap().text.as_ref().unwrap();
            assert_eq!(text.results.iter().map(|r| r.path.clone()).collect::<Vec<_>>(), [PathBuf::from("src/lib.rs")]);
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
            assert_eq!(names, ["app", "src", "README.md"]);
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
            assert_eq!(names, ["app", "src", "main.rs", "README.md"]);
            // Saving writes the file there, whole.
            let editor = v.open[0].view().unwrap().clone();
            editor.update(cx, |e, _| e.buffer.insert("more "));
            v.save(0, cx);
            // Staging is the workspace's call too.
            v.git_op("Staging…", git::GitOp::Stage(vec!["README.md".into()]), cx);
        });
        cx.run_until_parked();
        let seen = calls_seen(&calls);
        assert!(seen.iter().any(|c| matches!(c, Call::WriteFile(w) if w.path == "README.md" && w.text == "more text of README.md\n")), "{seen:?}");
        assert!(seen.iter().any(|c| matches!(c, Call::GitStage(g) if g.paths == ["README.md"])), "{seen:?}");
        view.update(cx, |v, cx| {
            assert!(!v.is_dirty(0, cx), "saved");
            // Merging is not among the calls: said so, not done.
            v.branch_op(shed_git::session::BranchOp::Merge("dev".into()), cx);
            assert!(v.git.as_ref().unwrap().error.as_deref().is_some_and(|e| e.contains("remote workspace")));
        });
        // The search popup: names from the workspace's QuickOpen, text from
        // its Search topic; a hit opens the file there, the match selected.
        view.update_in(cx, |v, window, cx| window.focus(&v.tree_focus, cx));
        cx.simulate_keystrokes("secondary-p");
        cx.simulate_input("main");
        settle(cx);
        view.read_with(cx, |v, _| assert_eq!(v.find.as_ref().unwrap().names.iter().map(|n| n.0.clone()).collect::<Vec<_>>(), [PathBuf::from("src/main.rs")]));
        cx.simulate_keystrokes("tab");
        settle(cx);
        assert_eq!(popup_scope(&view, cx), Some(Scope::Both));
        let subs = api.fake_subscriptions();
        let (_, tx) = subs.iter().find(|(t, _)| matches!(t, shed_api::topics::Topic::Search(s) if s.query == "main")).expect("a search there");
        use shed_api::topics::{Event, SearchDone, SearchHit, SearchHits};
        use shed_client::nexus_api::SubEvent;
        let hit = SearchHit { line: 1, text: "text of src/main.rs".into(), ranges: vec![12, 16] };
        tx.send_blocking(SubEvent::Event(Event::SearchHits(SearchHits { path: "src/main.rs".into(), hits: vec![hit] }))).unwrap();
        tx.send_blocking(SubEvent::Event(Event::SearchDone(SearchDone::default()))).unwrap();
        settle(cx);
        let items = view.read_with(cx, |v, _| {
            let p = v.find.as_ref().unwrap();
            assert!(!p.text.as_ref().unwrap().running);
            p.items.clone()
        });
        assert_eq!(items, [find::Item::Section(Scope::Names), find::Item::Name(0), find::Item::Section(Scope::Text), find::Item::File(0), find::Item::Hit(0, 0)]);
        cx.simulate_keystrokes("down down enter");
        settle(cx);
        view.read_with(cx, |v, cx| {
            let file = &v.open[v.active.unwrap()];
            assert_eq!(file.path, root.join("src/main.rs"));
            assert_eq!(file.view().expect("read from there").read(cx).buffer.selected_text(), "main");
        });
        // Renaming, duplicating, deleting and dropping files in: the
        // workspace's calls; the open file follows its new name.
        let dropped = tempfile::tempdir().unwrap();
        std::fs::write(dropped.path().join("blob.bin"), [0u8, 1, 2, 255]).unwrap();
        let before = calls_seen(&calls).len();
        view.update(cx, |v, cx| {
            v.rename(&root.join("README.md"), "READ.md", cx);
            v.duplicate(root.join("src/main.rs"), cx);
            v.delete(root.join("src/main.rs"), cx);
            v.drop_paths(vec![dropped.path().join("blob.bin")], root.join("src"), cx);
        });
        cx.run_until_parked();
        let new: Vec<Call> = calls_seen(&calls)[before..].to_vec();
        let tab = crate::workspace_api::tab(view.read_with(cx, |v, _| v.tab));
        let mv = |from: &str, to: &str| api::EntryMove { tab: tab.clone(), from: from.into(), to: to.into() };
        assert!(new.contains(&Call::RenameEntry(mv("README.md", "READ.md"))), "{new:?}");
        assert!(new.contains(&Call::CopyEntry(mv("src/main.rs", "src/main copy.rs"))), "{new:?}");
        assert!(new.iter().any(|c| matches!(c, Call::DeleteEntry(p) if p.path == "src/main.rs")), "{new:?}");
        assert!(new.iter().any(|c| matches!(c, Call::UploadFile(u) if u.path == "src/blob.bin" && crate::workspace_api::decode(&u.data) == Some(vec![0, 1, 2, 255]))), "{new:?}");
        view.read_with(cx, |v, _| {
            assert!(v.open.iter().any(|f| f.path == root.join("READ.md")));
            assert!(!v.open.iter().any(|f| f.path == root.join("src/main.rs")), "deleted: closed");
        });
    }

    /// Draws the window, so what was drawn can be found and clicked.
    fn draw(cx: &mut gpui::VisualTestContext) {
        for _ in 0..2 {
            cx.update(|window, _| window.refresh());
            cx.run_until_parked();
        }
    }

    fn click_on(cx: &mut gpui::VisualTestContext, selector: &'static str) {
        draw(cx);
        let at = cx.debug_bounds(selector).unwrap_or_else(|| panic!("{selector} not drawn")).center();
        cx.simulate_click(at, gpui::Modifiers::none());
        cx.run_until_parked();
    }

    /// A file this machine cannot show here (not text) opens with the
    /// system's app instead, from where it would have shown and from the
    /// tree's menu.
    #[gpui::test]
    fn a_local_file_that_cannot_be_shown_opens_with_the_default_app(cx: &mut gpui::TestAppContext) {
        let (_dir, root, view, cx) = files_project(cx);
        let pdf = root.join("docs/manual.pdf");
        std::fs::write(&pdf, b"%PDF-1.7\n\0\x01binary").unwrap();
        view.update(cx, |v, cx| {
            v.open_path(pdf.clone(), None, cx);
            assert!(matches!(v.open[v.active.unwrap()].content, Content::Binary));
            let labels = menu_labels(&v.row_menu(&root.join("a.txt"), false));
            assert!(labels.iter().any(|l| l == "Open with Default App"), "{labels:?}");
            assert!(!labels.iter().any(|l| l == "Download…"), "{labels:?}");
            assert!(!menu_labels(&v.row_menu(&root.join("docs"), true)).iter().any(|l| l == "Open with Default App"), "files only");
        });
        click_on(cx, "cannot-show-open");
        assert_eq!(view.read_with(cx, |v, _| v.opened.clone()), [pdf]);
        assert!(cx.debug_bounds("cannot-show-reveal").is_some(), "and Show in File Manager");
        assert!(cx.debug_bounds("cannot-show-download").is_none(), "nothing to download here");
    }

    /// Another workspace's file downloads piece by piece (`ReadFileBytes`)
    /// to where the user chose; one that cannot be shown offers Download
    /// and Open; a file changing midway stops the download, leaving nothing.
    #[gpui::test]
    fn a_remote_projects_files_download_in_pieces(cx: &mut gpui::TestAppContext) {
        use shed_api::calls::{self as api, Call, Reply};
        use std::sync::Mutex;
        cx.update(|cx| {
            crate::theme::set_ui_scale(1.0);
            cx.set_global(crate::prompt::CurrentUi(UiColors::default()));
        });
        let chunk = api::MAX_FILE_CHUNK as usize;
        let file: Vec<u8> = (0..2 * chunk + 777).map(|i| (i % 251) as u8).collect();
        let calls: Arc<Mutex<Vec<Call>>> = Arc::default();
        let (seen, bytes) = (calls.clone(), file.clone());
        let entry = |name: &str, dir: bool| api::FolderEntry { name: name.into(), dir, ignored: false };
        let api = shed_client::nexus_api::NexusApi::fake(Arc::new(move |_, call| {
            seen.lock().unwrap().push(call.clone());
            match call {
                Call::ListFolder(p) if p.path.is_empty() => Ok(Reply::Folder(vec![entry("docs", true), entry("manual.pdf", false), entry("install.sh", false)])),
                Call::ReadFile(p) => Ok(Reply::File(api::FileContent {
                    path: p.path.clone(),
                    kind: api::FileKind::Binary,
                    text: String::new(),
                    lang: None,
                    highlights: Vec::new(),
                    picture: None,
                    size: bytes.len() as f64,
                })),
                Call::ReadFileBytes(r) => {
                    let from = r.offset as usize;
                    let to = (from + (r.len as usize).min(chunk)).min(bytes.len());
                    // `changing.bin` is another file at every piece.
                    let modified = if r.path == "changing.bin" { r.offset } else { 1.0 };
                    Ok(Reply::FileBytes(api::FileBytes {
                        data: crate::workspace_api::encode(&bytes[from..to]),
                        offset: r.offset,
                        size: bytes.len() as f64,
                        modified,
                        media_type: "application/pdf".into(),
                        done: to == bytes.len(),
                    }))
                }
                _ => Ok(Reply::Done),
            }
        }));
        let root = PathBuf::from("/srv/app");
        let project = Project { root: root.clone(), open: vec![root.join("manual.pdf")], ..Default::default() };
        let here = tempfile::tempdir().unwrap();
        let copies = here.path().join("opened");
        let (view, cx) = cx.add_window_view(|_, cx| {
            let mut v = ProjectView::new(BenchId::new(), TabId::new(), &project, Rgb::hex(0xFF8A57), KeeperConn::detached(), Settings::default(), Some(api.workspace("w1")), cx);
            v.copies = copies.clone();
            v
        });
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.run_until_parked();
        view.read_with(cx, |v, _| {
            assert!(matches!(v.open[0].content, Content::Binary));
            // Files download from the tree's menu; folders do not.
            assert!(menu_labels(&v.row_menu(&root.join("manual.pdf"), false)).iter().any(|l| l == "Download…"));
            assert!(!menu_labels(&v.row_menu(&root.join("manual.pdf"), false)).iter().any(|l| l == "Open with Default App"));
            let folder = v.row_menu(&root.join("docs"), true);
            assert!(folder.iter().any(|e| matches!(e, MenuEntry::Disabled { label, .. } if label.as_ref() == "Download…")));
        });

        // Download…: asks where (in the downloads folder, by its name), then
        // fetches the pieces in order into a hidden file put in place at the end.
        click_on(cx, "cannot-show-download");
        assert!(cx.did_prompt_for_new_path());
        let target = here.path().join("saved.pdf");
        let chosen = target.clone();
        cx.simulate_new_path_selection(move |_| Some(chosen));
        cx.run_until_parked();
        assert!(std::fs::read(&target).unwrap() == file, "the pieces make the file");
        assert!(!here.path().join(".saved.pdf.part").exists());
        let offsets: Vec<f64> = calls_seen(&calls).iter().filter_map(|c| if let Call::ReadFileBytes(r) = c { Some(r.offset) } else { None }).collect();
        assert_eq!(offsets, [0.0, chunk as f64, 2.0 * chunk as f64]);
        view.read_with(cx, |v, _| {
            assert!(v.download.is_none() && v.downloaded.as_ref() == Some(&target));
            assert!(v.opened.is_empty(), "saved, not opened");
        });
        draw(cx);
        assert!(cx.debug_bounds("download-reveal").is_some(), "where it went, shown");

        // Open: a copy in a folder of its own, opened with the system's app.
        click_on(cx, "cannot-show-open");
        let opened = view.read_with(cx, |v, _| v.opened.clone());
        assert_eq!(opened.len(), 1);
        assert!(opened[0].starts_with(&copies) && opened[0].ends_with("manual.pdf"), "{opened:?}");
        assert!(std::fs::read(&opened[0]).unwrap() == file);

        // A script is downloaded, never opened from here.
        view.update(cx, |v, cx| v.open_path(root.join("install.sh"), None, cx));
        cx.run_until_parked();
        draw(cx);
        assert!(cx.debug_bounds("cannot-show-download").is_some());
        assert!(cx.debug_bounds("cannot-show-open").is_none(), "no Open for what would run");

        // A file that changes on the way: stopped, said why, nothing left.
        let changing = here.path().join("changing.bin");
        view.update(cx, |v, cx| v.download_to(root.join("changing.bin"), changing.clone(), false, cx));
        cx.run_until_parked();
        assert!(!changing.exists() && !here.path().join(".changing.bin.part").exists());
        view.read_with(cx, |v, _| {
            assert!(v.download.is_none());
            assert!(v.notice.as_deref().is_some_and(|n| n.contains("changed")), "{:?}", v.notice);
        });
    }

    fn calls_seen(calls: &std::sync::Mutex<Vec<shed_api::calls::Call>>) -> Vec<shed_api::calls::Call> {
        calls.lock().unwrap().clone()
    }
}

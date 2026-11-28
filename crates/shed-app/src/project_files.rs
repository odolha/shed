//! A project tab's file commands (a child module of `project_view.rs`):
//! renaming in the tree's row, deleting to the trash, duplicating, cutting,
//! copying and pasting, and dropping: files and folders dragged onto a
//! folder of the tree (moved, or copied with Ctrl, Option on macOS), files
//! from the file manager (copied in). Done on the disk for a folder on this
//! machine (`shed_project::ops`), as the workspace's calls for another's
//! (`project_remote.rs`). Afterwards the tree keeps what is open and
//! selected, open files follow their file (with their unsaved edits and the
//! copies kept aside), the bench's bookmarks follow, and Git is read again.
//!
//! Nothing is written over: a name already taken in the folder something is
//! pasted or dropped into is kept, and the newcomer named as a copy
//! (`a copy.txt`, `a copy 2.txt`).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{Context, Focusable, PromptLevel, SharedString, Window, div, prelude::*, px, svg};
use shed_project::ops;
use shed_proto::ClientMsg;

use super::{Content, Disk, Panel, ProjectView};
use crate::assets::icon;
use crate::line_editor::{EditorEvent, LineEditor};
use crate::theme::hsla;

/// A collapsed folder opens when a drag rests on it this long.
const OPEN_ON_HOVER: Duration = Duration::from_millis(600);

/// A file or folder cut or copied in the tree, to paste.
pub(super) struct Clip {
    pub path: PathBuf,
    pub cut: bool,
}

/// A file or folder dragged in the tree, drawn small under the pointer.
#[derive(Clone)]
pub(super) struct DraggedEntry {
    pub path: PathBuf,
    pub name: SharedString,
    pub dir: bool,
}

impl Render for DraggedEntry {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ui = crate::theme::current_ui(cx);
        div()
            .flex()
            .items_center()
            .gap_1p5()
            .px_2()
            .py_0p5()
            .rounded_md()
            .bg(hsla(ui.tab_active))
            .border_1()
            .border_color(hsla(ui.divider))
            .text_size(px(12.0))
            .text_color(hsla(ui.text))
            .child(svg().path(icon(if self.dir { "folder" } else { "file" })).size(px(13.0)).text_color(hsla(ui.text_dim)))
            .child(self.name.clone())
    }
}

/// Whether a drop copies rather than moves: Ctrl held while dropping
/// (Option on macOS, as in the Finder).
pub(super) fn copying(window: &Window) -> bool {
    let m = window.modifiers();
    if cfg!(target_os = "macos") { m.alt } else { m.control }
}

/// Whether `entry` dropped into `folder` does something: never into itself
/// or a folder of its own, nor (moved) into the folder it is in.
pub(super) fn takes(entry: &Path, folder: &Path, copy: bool) -> bool {
    !folder.starts_with(entry) && (copy || entry.parent() != Some(folder))
}

fn name_of(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

impl ProjectView {
    /// Whether something is at `path` in the project (as listed, for another
    /// workspace's).
    pub(super) fn entry_exists(&self, path: &Path) -> bool {
        match &self.remote {
            None => path.symlink_metadata().is_ok(),
            Some(r) => r.has(path),
        }
    }

    pub(super) fn entry_is_dir(&self, path: &Path) -> bool {
        match &self.remote {
            None => path.symlink_metadata().is_ok_and(|m| m.is_dir()),
            Some(r) => r.is_dir(path),
        }
    }

    /// The selected file or folder the tree's keys act on: not the project's
    /// folder itself.
    pub(super) fn selected_entry(&self) -> Option<PathBuf> {
        self.selected.clone().filter(|p| *p != self.root && p.starts_with(&self.root))
    }

    // ---------------------------------------------------------------- rename

    /// Opens the field renaming `path`, in its row, the name without its
    /// extension selected.
    pub(super) fn start_rename(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if path == self.root || !path.starts_with(&self.root) {
            return;
        }
        self.panel = Panel::Files;
        let name = name_of(&path);
        let stem = ops::stem_chars(&name, self.entry_is_dir(&path));
        let editor = cx.new(|cx| LineEditor::selecting(name, 0..stem, cx).submit_on_blur(window, cx).without_hint());
        window.focus(&editor.read(cx).focus_handle(cx), cx);
        let sub = cx.subscribe_in(&editor, window, |this, editor, event: &EditorEvent, window, cx| {
            let Some((path, ..)) = this.renaming.take() else { return };
            if let EditorEvent::Submit(name) = event {
                this.rename(&path, name.trim(), cx);
            }
            // Enter or Escape: back to the tree (a click elsewhere keeps its focus).
            if editor.read(cx).focus_handle(cx).is_focused(window) {
                window.focus(&this.tree_focus, cx);
            }
            cx.notify();
        });
        self.selected = Some(path.clone());
        if let Some(i) = self.selected_index() {
            self.scroll.scroll_to_item(i, gpui::ScrollStrategy::Nearest);
        }
        self.renaming = Some((path, editor, sub));
        cx.notify();
    }

    /// Renames `path` to `name`, in its folder: never to a name with
    /// slashes, nor one another entry there has.
    pub(super) fn rename(&mut self, path: &Path, name: &str, cx: &mut Context<Self>) {
        let old = name_of(path);
        if name.is_empty() || name == old {
            return;
        }
        if let Err(why) = ops::check_name(name) {
            self.notice = Some(format!("Cannot rename {old}: {why}"));
            return cx.notify();
        }
        let to = path.parent().unwrap_or(&self.root).join(name);
        // (Only a change of case may name the same entry, where case is ignored.)
        if self.entry_exists(&to) && !name.eq_ignore_ascii_case(&old) {
            self.notice = Some(format!("Cannot rename {old}: “{name}” is there already"));
            return cx.notify();
        }
        self.move_to(path.to_path_buf(), to, cx);
    }

    // ----------------------------------------------------- move, copy, delete

    /// Moves (or renames) an entry to `to`, then follows it there.
    fn move_to(&mut self, from: PathBuf, to: PathBuf, cx: &mut Context<Self>) {
        if self.remote.is_some() {
            return self.remote_transfer(from, to, false, cx);
        }
        match ops::move_entry(&from, &to) {
            Ok(()) => self.moved(&from, &to, cx),
            Err(e) => {
                self.notice = Some(format!("Cannot move {}: {e}", name_of(&from)));
                cx.notify();
            }
        }
    }

    /// Copies an entry (a folder whole) to `to`, then shows the copy.
    fn copy_to(&mut self, from: PathBuf, to: PathBuf, cx: &mut Context<Self>) {
        if self.remote.is_some() {
            return self.remote_transfer(from, to, true, cx);
        }
        match ops::copy_entry(&from, &to) {
            Ok(()) => self.copied(&to, cx),
            Err(e) => {
                self.notice = Some(format!("Cannot copy {}: {e}", name_of(&from)));
                cx.notify();
            }
        }
    }

    /// Puts `from` into the folder `into`, copied or moved, under a free
    /// name (a copy's when its own is taken there). Whether it was done (not
    /// a move to where it is already, nor into itself).
    pub(super) fn transfer(&mut self, from: PathBuf, into: PathBuf, copy: bool, cx: &mut Context<Self>) -> bool {
        let name = name_of(&from);
        if into.starts_with(&from) {
            self.notice = Some(format!("Cannot put {name} into itself"));
            cx.notify();
            return false;
        }
        if !copy && from.parent() == Some(into.as_path()) {
            return false;
        }
        let dir = self.entry_is_dir(&from);
        let to = into.join(ops::free_name(&name, dir, |n| self.entry_exists(&into.join(n))));
        if copy { self.copy_to(from, to, cx) } else { self.move_to(from, to, cx) }
        true
    }

    /// Makes a copy of an entry next to it: `a copy.txt`.
    pub(super) fn duplicate(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let Some(folder) = path.parent().map(Path::to_path_buf) else { return };
        let name = ops::free_name(&name_of(&path), self.entry_is_dir(&path), |n| self.entry_exists(&folder.join(n)));
        self.copy_to(path, folder.join(name), cx);
    }

    /// Asks, then moves an entry to the trash.
    pub(super) fn ask_delete(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if path == self.root || !path.starts_with(&self.root) {
            return;
        }
        let name = name_of(&path);
        let message = if self.entry_is_dir(&path) { format!("Move the folder “{name}” and everything in it to the trash?") } else { format!("Move “{name}” to the trash?") };
        let unsaved = (0..self.open.len()).any(|i| self.open[i].path.starts_with(&path) && self.is_dirty(i, cx));
        let detail = match (&self.remote, unsaved) {
            (Some(_), false) => "It goes to the trash of the workspace it is on, to be restored from there.",
            (Some(_), true) => "It goes to the trash of the workspace it is on. Files of it open here with unsaved changes stay open, marked deleted.",
            (None, false) => "You can restore it from the trash.",
            (None, true) => "You can restore it from the trash. Files of it open here with unsaved changes stay open, marked deleted.",
        };
        let answer = window.prompt(PromptLevel::Warning, &message, Some(detail), &["Move to Trash", "Cancel"], cx);
        cx.spawn(async move |this, cx| {
            if let Ok(0) = answer.await {
                this.update(cx, |this, cx| this.delete(path, cx)).ok();
            }
        })
        .detach();
    }

    /// Moves an entry to the trash (the workspace's, for another workspace's
    /// project).
    pub(super) fn delete(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if self.remote.is_some() {
            return self.remote_delete(path, cx);
        }
        match ops::trash(&path, &self.trash) {
            Ok(()) => self.deleted(&path, cx),
            Err(e) => {
                self.notice = Some(format!("Cannot move {} to the trash: {e}", name_of(&path)));
                cx.notify();
            }
        }
    }

    // ------------------------------------------------------------- clipboard

    /// Cuts or copies the selected entry, to paste in a folder.
    pub(super) fn clip_selected(&mut self, cut: bool, cx: &mut Context<Self>) {
        if let Some(path) = self.selected_entry() {
            self.clip = Some(Clip { path, cut });
            cx.notify();
        }
    }

    /// Pastes what was cut (moved) or copied into `into`.
    pub(super) fn paste(&mut self, into: PathBuf, cx: &mut Context<Self>) {
        let Some((from, cut)) = self.clip.as_ref().map(|c| (c.path.clone(), c.cut)) else { return };
        if self.transfer(from, into, !cut, cx) && cut {
            self.clip = None;
        }
    }

    // ------------------------------------------------------------------ drops

    /// A tree entry dropped on a row: into `into`, moved or copied.
    pub(super) fn drop_entry(&mut self, path: PathBuf, into: PathBuf, copy: bool, cx: &mut Context<Self>) {
        self.drag_hover = None;
        self.transfer(path, into, copy, cx);
    }

    /// Files and folders dropped from the file manager: copied into `into`.
    pub(super) fn drop_paths(&mut self, paths: Vec<PathBuf>, into: PathBuf, cx: &mut Context<Self>) {
        self.drag_hover = None;
        if self.remote.is_some() {
            return self.remote_upload(paths, into, cx);
        }
        let mut added = Vec::new();
        let mut failed = Vec::new();
        for from in paths {
            let name = name_of(&from);
            let to = into.join(ops::free_name(&name, from.is_dir(), |n| self.entry_exists(&into.join(n))));
            match ops::copy_entry(&from, &to) {
                Ok(()) => added.push(to),
                Err(e) => failed.push(format!("{name} ({e})")),
            }
        }
        if !failed.is_empty() {
            self.notice = Some(format!("Could not copy in {}", failed.join(", ")));
        }
        let refs: Vec<&Path> = added.iter().map(PathBuf::as_path).collect();
        self.entries_changed(&[], &refs, cx);
        if let Some(first) = added.first() {
            self.reveal(first, cx);
        }
    }

    /// A drag moved over a row: `folder` is the collapsed folder there (none
    /// for anything else). Resting on one opens it after a moment.
    pub(super) fn drag_over_row(&mut self, folder: Option<PathBuf>, cx: &mut Context<Self>) {
        match folder {
            Some(p) if self.drag_hover.as_ref().is_some_and(|(q, _)| *q == p) => {}
            Some(p) => {
                let wait = p.clone();
                let task = cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(OPEN_ON_HOVER).await;
                    this.update(cx, |this, cx| {
                        if this.drag_hover.as_ref().is_some_and(|(q, _)| *q == wait) && cx.has_active_drag() && !this.expanded.contains(&wait) {
                            this.toggle(&wait, cx);
                        }
                    })
                    .ok();
                });
                self.drag_hover = Some((p, task));
            }
            None => self.drag_hover = None,
        }
    }

    // -------------------------------------------------------------- following

    /// `from` is at `to` now: the tree keeps what was open and selected in
    /// it, open files follow (their unsaved edits too), and so do the
    /// bench's bookmarks.
    pub(super) fn moved(&mut self, from: &Path, to: &Path, cx: &mut Context<Self>) {
        let follow = |p: &Path| ops::moved(p, from, to);
        self.expanded = self.expanded.iter().map(|p| follow(p).unwrap_or_else(|| p.clone())).collect();
        if let Some(new) = self.selected.as_deref().and_then(follow) {
            self.selected = Some(new);
        }
        if let Some(c) = &mut self.clip
            && let Some(new) = ops::moved(&c.path, from, to)
        {
            c.path = new;
        }
        for i in 0..self.open.len() {
            if matches!(self.open[i].content, Content::Diff(_)) {
                continue;
            }
            if let Some(new) = follow(&self.open[i].path) {
                self.retarget(i, new, cx);
            }
        }
        // Bookmarks are of this machine's files.
        if self.remote.is_none() {
            self.conn.send_msg(ClientMsg::MoveBookmarks { bench: self.bench, from: from.to_path_buf(), to: to.to_path_buf() });
        }
        self.blame = None;
        self.publish();
        self.entries_changed(&[from], &[to], cx);
        self.reveal(to, cx);
    }

    /// An open file's file is at `new` now: its edits kept aside go with it,
    /// and it is coloured for its name.
    fn retarget(&mut self, i: usize, new: PathBuf, cx: &mut Context<Self>) {
        let old = std::mem::replace(&mut self.open[i].path, new.clone());
        shed_project::recovery::moved(&self.recovery_key(&old), &self.recovery_key(&new));
        // Edits on their way aside go under the new name.
        if self.open[i].view().is_some() && (self.open[i].recovery.is_some() || self.is_dirty(i, cx)) {
            self.schedule_recovery(i, cx);
        }
        self.open[i].lang = shed_project::detect(&new);
        self.rehighlight(i, cx);
        if let Some(md) = self.open[i].md.as_ref().map(|m| m.view.clone()) {
            md.update(cx, |m, cx| m.set_path(new, cx));
        }
    }

    /// A copy was made at `to`: shown.
    pub(super) fn copied(&mut self, to: &Path, cx: &mut Context<Self>) {
        self.entries_changed(&[], &[to], cx);
        self.reveal(to, cx);
    }

    /// `path` went to the trash: its open files close, those with unsaved
    /// edits stay, marked deleted (saving writes them again).
    pub(super) fn deleted(&mut self, path: &Path, cx: &mut Context<Self>) {
        let open: Vec<usize> = (0..self.open.len()).filter(|&i| !matches!(self.open[i].content, Content::Diff(_)) && self.open[i].path.starts_with(path)).collect();
        for &i in open.iter().rev() {
            if self.is_dirty(i, cx) {
                self.open[i].disk = Disk::Deleted;
            } else {
                self.drop_file(i, cx);
            }
        }
        self.expanded.retain(|p| !p.starts_with(path));
        if self.selected.as_ref().is_some_and(|s| s.starts_with(path)) {
            self.selected = path.parent().map(Path::to_path_buf);
        }
        if self.clip.as_ref().is_some_and(|c| c.path.starts_with(path)) {
            self.clip = None;
        }
        self.entries_changed(&[path], &[], cx);
    }

    /// Entries went (`gone`) and came (`added`): the file list, the tree and
    /// Git follow at once (the folder watch says so too, a moment later). A
    /// folder that came is walked again with the rest, and watched.
    pub(super) fn entries_changed(&mut self, gone: &[&Path], added: &[&Path], cx: &mut Context<Self>) {
        let now = Instant::now();
        for p in added {
            self.recent.insert(p.to_path_buf(), now);
        }
        match &mut self.remote {
            Some(r) => {
                for p in gone.iter().chain(added) {
                    r.forget_around(p);
                }
            }
            None if added.iter().any(|p| p.is_dir()) => self.start_walk(cx),
            None => {
                let excluder = shed_project::Excluder::new(&self.root, &self.exclude);
                let mut files = (*self.files).clone();
                for p in gone {
                    if let Ok(rel) = p.strip_prefix(&self.root) {
                        files.retain(|f| !f.starts_with(rel));
                    }
                }
                for p in added {
                    if let Ok(rel) = p.strip_prefix(&self.root)
                        && p.is_file()
                        && !excluder.excludes(p, false)
                        && let Err(at) = files.binary_search_by(|f| f.as_path().cmp(rel))
                    {
                        files.insert(at, rel.to_path_buf());
                    }
                }
                self.files = Arc::new(files);
            }
        }
        self.rebuild();
        self.git_refresh(cx);
        cx.notify();
    }
}

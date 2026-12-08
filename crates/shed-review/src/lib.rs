//! Reviewing what Claude did in an AI tab, as data. For this turn or the
//! whole session, each repository of the tab's folders is compared with
//! the snapshot the keeper took as the scope began (`AiTab::snapshots`,
//! `shed_git::snapshot`): every file that differs since, one change each
//! (from then to now), labelled by how far it went (not staged, staged,
//! committed, pushed), with its diff, a key and a fingerprint for its
//! Viewed mark, and explanations asked of a copy of the session. Files the
//! session's tool calls did not edit (`touched`) are set apart
//! (`Change::meanwhile`): another session's, the user's, or a command's.
//! Repositories elsewhere are read only where the session edited files,
//! and without a snapshot (older turns, `cd`'d into, first edited mid
//! turn) only those files are listed; files outside any repository as they
//! are now. No UI and no threads: callers run `read_tab` (or `plan`, then
//! `read_plan`) and `ExplainRequest::ask` where blocking is fine, and draw
//! or send what they return.

use std::path::{Path, PathBuf};

use shed_ai::Entry;
use shed_ai::aside::ToExplain;
use shed_git::{Hunk, LineKind, Repo};
use shed_model::AiTab;
use shed_project::picture::{PictureData, is_picture};

pub mod list;

/// The title of a repository's changes the session did not make itself…
pub const MEANWHILE: &str = "Changed meanwhile, not by this session";
/// …when it ran commands, which may have made them.
pub const MEANWHILE_BY_COMMAND: &str = "Changed meanwhile, maybe by a command";

/// More than this many changed files are not all read.
pub const MOST: usize = 300;

/// At most this many diff lines go into one request to explain…
pub const EXPLAIN_LINES: usize = 4000;
/// …and at most this many of one file's.
pub const EXPLAIN_FILE_LINES: usize = 150;

/// What the review covers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    /// Since the last prompt was sent.
    Turn,
    /// Since the session's first prompt.
    Session,
}

/// At most this many lines of a file outside Git are shown.
pub const FILE_LINES: usize = 3000;

/// How far a change went.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Layer {
    Unstaged { untracked: bool },
    Staged,
    Committed { hash: String, pushed: bool },
    /// A file outside any Git repository: nothing to compare it with, so
    /// its contents as they are now.
    File,
}

/// One file's change, in one layer.
#[derive(Clone, Debug)]
pub struct Change {
    /// Its repository, by its place in `Found::repos`.
    pub repo: usize,
    pub layer: Layer,
    /// Relative to the repository's root.
    pub path: String,
    /// Git's letter for it: `M`, `A`, `D`, `R`.
    pub code: char,
    pub hunks: Vec<Hunk>,
    /// Of what it is now, to tell whether what was viewed is still it.
    pub hash: String,
    /// For a picture: its two versions, shown side by side in place of hunks.
    pub pictures: Option<(Option<PictureData>, Option<PictureData>)>,
    /// Changed since the scope began, but not in a file this session's
    /// tool calls edited: someone else's (another session, the user, a
    /// tool), or one of its commands'. Listed in a group of its own.
    pub meanwhile: bool,
    /// Its hunks are against what its layer applies to (the index for one
    /// not staged, HEAD for one staged), so each can be staged, discarded
    /// or unstaged by itself. Not when it is shown from the scope's
    /// snapshot and the file was staged or committed in between.
    pub patchable: bool,
}

impl Change {
    /// What its Viewed mark and explanation are kept under: the repository,
    /// the layer and the path.
    pub fn key(&self, root: &Path) -> String {
        format!("{}|{}|{}", root.display(), list::layer_key(&self.layer), self.path)
    }
}

/// A commit made in the scope.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitInfo {
    pub hash: String,
    pub short: String,
    pub subject: String,
    pub pushed: bool,
}

/// A repository in the review (or a folder of files outside Git).
#[derive(Clone, Debug)]
pub struct RepoReview {
    /// For files outside Git, their folder (nothing runs `git` in it).
    pub repo: Repo,
    /// Its folder's name.
    pub name: String,
    /// Not in the tab's folders: in the review because the session changed
    /// something there.
    pub outside: bool,
    /// `false` for files outside any Git repository (changes in `Layer::File`).
    pub git: bool,
    /// Where the branch was when the scope began (`None`: the reflog does not
    /// go back that far; only what is not committed is shown).
    pub base: Option<String>,
    /// Newest first.
    pub commits: Vec<CommitInfo>,
    /// No snapshot of it from the scope's start: only the files the
    /// session edited are listed (not everything that changed in it).
    pub only_edited: bool,
}

/// What reading the repositories found.
#[derive(Clone, Debug, Default)]
pub struct Found {
    pub repos: Vec<RepoReview>,
    pub changes: Vec<Change>,
    /// More changes than were read (`MOST`).
    pub cut: bool,
    /// The session ran shell commands in the scope: changes it did not
    /// edit may still be theirs ("changed meanwhile, maybe by a command").
    pub commands: bool,
    /// The tab's own repositories are not compared with a snapshot from the
    /// scope's start: only the files Claude edited itself are listed.
    pub fallback: Option<Fallback>,
}

impl Found {
    /// A change's key (`Change::key` under its repository's root).
    pub fn key(&self, c: &Change) -> String {
        c.key(&self.repos[c.repo].repo.root)
    }

    /// What a question about a change's file is kept under: the file (its
    /// repository and path), whatever layer, so its thread follows it from
    /// not staged to staged to committed.
    pub fn file_key(&self, c: &Change) -> String {
        format!("{}|{}", self.repos[c.repo].repo.root.display(), c.path)
    }

    /// The changes a thread is about: those of its file (`about` a file
    /// key), or every one of the session's own (`ALL`; not those made
    /// meanwhile).
    pub fn about(&self, about: &str) -> Vec<usize> {
        (0..self.changes.len()).filter(|&i| if about == ALL { !self.changes[i].meanwhile } else { self.file_key(&self.changes[i]) == about }).collect()
    }

    /// Whether a change is marked viewed as it is now, by an AI tab's marks.
    pub fn is_viewed(&self, c: &Change, viewed: &[(String, String)]) -> bool {
        is_viewed(viewed, &self.key(c), &c.hash)
    }

    /// The explanation kept for a change: its text, and whether it is of the
    /// change as it is now (else it was of an earlier version).
    pub fn explanation(&self, c: &Change, explained: &[(String, String, String)]) -> Option<(String, bool)> {
        let key = self.key(c);
        explained.iter().rev().find(|(k, _, _)| *k == key).map(|(_, h, t)| (t.clone(), *h == c.hash))
    }

    /// The changes of the session's own (not `meanwhile`), by their place.
    pub fn own(&self) -> Vec<usize> {
        (0..self.changes.len()).filter(|&i| !self.changes[i].meanwhile).collect()
    }

    /// The title of a repository's group of changes made meanwhile.
    pub fn meanwhile_title(&self) -> &'static str {
        if self.commands { MEANWHILE_BY_COMMAND } else { MEANWHILE }
    }

    /// What the review says above its list when it shows less than usual
    /// (`fallback`).
    pub fn note(&self, scope: Scope) -> Option<&'static str> {
        Some(match (self.fallback?, scope) {
            (Fallback::Older, Scope::Turn) => "Older turn: only files Claude edited itself are shown",
            (Fallback::Older, Scope::Session) => "Older session: only files Claude edited itself are shown",
            (Fallback::Missing, Scope::Turn) => "No snapshot of the repositories from the start of this turn: only files Claude edited itself are shown",
            (Fallback::Missing, Scope::Session) => "No snapshot of the repositories from the start of this session: only files Claude edited itself are shown",
            (Fallback::Pending, _) => "The snapshot of this turn is still being taken: only files Claude edited itself are shown for now",
        })
    }

    /// The repository to commit what is staged in: the first with something staged.
    pub fn staged_repo(&self) -> Option<&Repo> {
        self.changes.iter().find(|c| c.layer == Layer::Staged).map(|c| &self.repos[c.repo].repo)
    }

    /// A request to explain these changes (by their place in `changes`),
    /// each with its diff, cut to fit the budget (`EXPLAIN_LINES`, at most
    /// `EXPLAIN_FILE_LINES` a file).
    pub fn explain_request(&self, which: &[usize]) -> ExplainRequest {
        let several = self.repos.len() > 1;
        let mut request = ExplainRequest::default();
        let mut budget = EXPLAIN_LINES;
        for &i in which {
            let Some(c) = self.changes.get(i) else { continue };
            let state = match &c.layer {
                Layer::Unstaged { .. } => "not staged".to_string(),
                Layer::Staged => "staged".to_string(),
                Layer::Committed { hash, pushed } => {
                    let subject = self.repos[c.repo].commits.iter().find(|x| x.hash == *hash).map(|x| x.subject.clone()).unwrap_or_default();
                    format!("{} in commit {} \u{201c}{subject}\u{201d}", if *pushed { "pushed" } else { "committed" }, &hash[..hash.len().min(8)])
                }
                Layer::File => "not in a Git repository: its contents now".to_string(),
            };
            // Its diff, cut short: the copy knows the conversation, and can read files.
            let mut diff = String::new();
            for line in c.hunks.iter().flat_map(|h| &h.lines).take(EXPLAIN_FILE_LINES.min(budget)) {
                let sign = match line.kind {
                    LineKind::Added => '+',
                    LineKind::Removed => '-',
                    LineKind::Context => ' ',
                };
                diff.push(sign);
                diff.push_str(line.text.trim_end_matches('\n'));
                diff.push('\n');
                budget = budget.saturating_sub(1);
            }
            let path = if several { format!("{}/{}", self.repos[c.repo].name, c.path) } else { c.path.clone() };
            request.asked.push((self.key(c), c.hash.clone()));
            request.files.push(ToExplain { path, state, diff });
        }
        request
    }
}

/// Changes to explain, asked of a copy of the session.
#[derive(Default)]
pub struct ExplainRequest {
    /// What goes in the question, one per change.
    pub files: Vec<ToExplain>,
    /// Each file's change: its key and fingerprint, to keep the answer under.
    pub asked: Vec<(String, String)>,
}

impl ExplainRequest {
    /// The keys of the changes asked about.
    pub fn keys(&self) -> Vec<String> {
        self.asked.iter().map(|(k, _)| k.clone()).collect()
    }

    /// Asks a copy of `session` (not saved, read-only, the session itself
    /// untouched) in `folder`; blocks while Claude Code answers. The answers
    /// by the file's place in `files`.
    pub fn ask(&self, folder: &Path, session: &str, model: Option<&str>) -> Result<Vec<(usize, String)>, String> {
        shed_ai::aside::explain_changes(&shed_ai::aside::claude_program(), folder, session, model, &self.files)
    }

    /// The answers as explanations to keep: (key, fingerprint, text), as
    /// `AiTab::explained` holds them.
    pub fn answered(&self, answer: Vec<(usize, String)>) -> Vec<(String, String, String)> {
        answer.into_iter().filter_map(|(n, text)| self.asked.get(n).map(|(key, hash)| (key.clone(), hash.clone(), text))).collect()
    }
}

/// What the thread about all the changes is kept under.
pub const ALL: &str = "";

/// The file key (`Found::file_key`) of the change with this key, from the
/// key alone.
pub fn file_key_of(key: &str) -> Option<String> {
    ["|worktree|", "|index|", "|file|", "|commit "]
        .iter()
        .filter_map(|mark| key.find(mark).map(|at| (at, *mark)))
        .min_by_key(|(at, _)| *at)
        .and_then(|(at, mark)| {
            let rest = &key[at + mark.len()..];
            // A commit's hash is followed by its own `|`.
            let path = if mark == "|commit " { rest.split_once('|')?.1 } else { rest };
            Some(format!("{}|{path}", &key[..at]))
        })
}

/// A thread of questions asked aside: its questions and answers, oldest
/// first, from an AI tab's `asked`.
pub fn thread(asked: &[(String, String, String)], about: &str) -> Vec<(String, String)> {
    asked.iter().filter(|(a, _, _)| a == about).map(|(_, q, a)| (q.clone(), a.clone())).collect()
}

impl ExplainRequest {
    /// Asks a copy of `session` (not saved, read-only, the session itself
    /// untouched) `question` about these changes, `thread` the questions
    /// and answers asked about them before; the answer streams to
    /// `on_text`. Blocks while Claude Code answers.
    pub fn ask_question(&self, folder: &Path, session: &str, model: Option<&str>, thread: &[(String, String)], question: &str, on_text: &mut dyn FnMut(&str)) -> Result<String, String> {
        shed_ai::aside::ask_about(&shed_ai::aside::claude_program(), folder, session, model, &self.files, thread, question, on_text)
    }
}

/// Keeps new explanations, each in place of any earlier one of its change.
pub fn keep_explained(explained: &mut Vec<(String, String, String)>, kept: &[(String, String, String)]) {
    for (key, hash, text) in kept {
        explained.retain(|(k, _, _)| k != key);
        explained.push((key.clone(), hash.clone(), text.clone()));
    }
}

/// Whether the change kept under `key` is marked viewed as it is now (`hash`).
pub fn is_viewed(viewed: &[(String, String)], key: &str, hash: &str) -> bool {
    viewed.iter().any(|(k, h)| k == key && h == hash)
}

/// Marks a change viewed (as it is now, `hash`), or not.
pub fn set_viewed(viewed: &mut Vec<(String, String)>, key: &str, hash: &str, on: bool) {
    viewed.retain(|(k, _)| k != key);
    if on {
        viewed.push((key.to_string(), hash.to_string()));
    }
}

/// A stable hash of a change's texts (FNV-1a), kept with Viewed marks.
pub fn fingerprint(old: &str, new: &str) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in old.bytes().chain([0u8]).chain(new.bytes()) {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{h:016x}")
}

/// When the scope began (Unix seconds): the turn's prompt, or the session's
/// first; `None` before any prompt with a time.
pub fn review_since(entries: &[Entry], scope: Scope) -> Option<u64> {
    let mut prompts = entries.iter().filter_map(|e| if let Entry::User { at, .. } = e { Some(*at) } else { None }).filter(|at| *at > 0);
    match scope {
        Scope::Turn => prompts.next_back(),
        Scope::Session => prompts.next(),
    }
}

/// The folders an AI tab works in: its own, then those it was given.
pub fn dirs(ai: &AiTab) -> Vec<PathBuf> {
    let mut dirs = vec![ai.folder.clone()];
    dirs.extend(ai.add_dirs.iter().cloned());
    dirs
}

pub use shed_ai::touched::{Touched, command_dirs};
use shed_ai::touched::{entry_at, touched_in};
use shed_model::{RepoSnapshot, TurnSnapshot};

/// What the tool calls in the scope touched (`Turn`: since the last
/// prompt), absolute (relative ones are taken from `folder`).
pub fn touched(entries: &[Entry], scope: Scope, folder: &Path) -> Touched {
    let start = match scope {
        Scope::Turn => entries.iter().rposition(|e| matches!(e, Entry::User { .. })).unwrap_or(0),
        Scope::Session => 0,
    };
    touched_in(&entries[start.min(entries.len())..], folder)
}

/// Why the review lists only the files Claude edited itself, in the tab's
/// own repositories too (`Found::fallback`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fallback {
    /// The scope began before Shed took snapshots of the repositories.
    Older,
    /// A snapshot was taken, but not of every repository of the tab (it
    /// took too long, failed, or `git gc` dropped it since).
    Missing,
    /// The turn's snapshot is still being taken.
    Pending,
}

/// What a review compares with: the repositories as the scope began.
#[derive(Clone, Debug, Default)]
pub enum Base {
    /// No snapshot from then.
    #[default]
    None,
    /// One being taken.
    Pending,
    Taken(Vec<RepoSnapshot>),
}

/// What a review reads, worked out from the tab and its conversation
/// (cheap: no `git`), to read where blocking is fine (`read_plan`).
#[derive(Clone, Debug, Default)]
pub struct Plan {
    /// The tab's folders.
    pub dirs: Vec<PathBuf>,
    /// What the scope's tool calls touched.
    pub touched: Touched,
    /// When the scope began (Unix seconds): commits since then, by Git's
    /// reflog, where there is no snapshot.
    pub since: Option<u64>,
    pub base: Base,
    /// The scope has a start (a message, or a turn Claude began): without
    /// a snapshot from then, the review says it shows less.
    pub started: bool,
}

/// The snapshot taken as the message `uuid`, sent at `at`, began its
/// turn: by its id, else by its time (a copy of the session may give its
/// messages new ids).
pub fn snapshot_of<'a>(snapshots: &'a [TurnSnapshot], uuid: &str, at: u64) -> Option<&'a TurnSnapshot> {
    if !uuid.is_empty()
        && let Some(s) = snapshots.iter().rev().find(|s| s.prompt && s.uuid == uuid)
    {
        return Some(s);
    }
    if at == 0 {
        return None;
    }
    snapshots.iter().filter(|s| s.prompt && s.at.abs_diff(at) <= 5).min_by_key(|s| s.at.abs_diff(at))
}

fn base_of(s: Option<&TurnSnapshot>) -> Base {
    match s {
        None => Base::None,
        Some(s) if s.pending => Base::Pending,
        Some(s) => Base::Taken(s.repos.clone()),
    }
}

/// Where a scope starts in the conversation (`entry`), when, and the
/// snapshot from then. This turn: the last message's, or a turn Claude (or
/// Shed's own note) began after it; this session: its first message's.
fn scope_start(ai: &AiTab, entries: &[Entry], scope: Scope) -> (usize, Option<u64>, Base, bool) {
    let users: Vec<(usize, u64, &str)> = entries
        .iter()
        .enumerate()
        .filter_map(|(i, e)| if let Entry::User { at, uuid, .. } = e { Some((i, *at, uuid.as_str())) } else { None })
        .collect();
    match scope {
        Scope::Session => match users.first() {
            None => (0, None, Base::None, false),
            Some(&(_, at, uuid)) => (0, review_since(entries, Scope::Session), base_of(snapshot_of(&ai.snapshots, uuid, at)), true),
        },
        Scope::Turn => {
            let last = users.last().copied();
            let user_at = last.map_or(0, |(_, at, _)| at);
            let session = ai.session.as_deref().unwrap_or_default();
            let later = ai.snapshots.iter().rev().find(|s| !s.prompt && !s.session.is_empty() && s.session == session && s.at >= user_at);
            if let Some(s) = later {
                let from = last.map_or(0, |(i, ..)| i + 1);
                // Its first entry (one with a time: a second's slack, as the
                // session's file may have it a moment earlier).
                let entry = (from..entries.len())
                    .find(|&i| {
                        let t = entry_at(&entries[i]);
                        t != 0 && t + 1 >= s.at
                    })
                    .unwrap_or(entries.len());
                return (entry, Some(s.at), base_of(Some(s)), true);
            }
            match last {
                None => (0, None, Base::None, false),
                Some((i, at, uuid)) => (i, (at > 0).then_some(at), base_of(snapshot_of(&ai.snapshots, uuid, at)), true),
            }
        }
    }
}

/// What reading an AI tab's review in a scope takes (see `Plan`).
pub fn plan(ai: &AiTab, entries: &[Entry], scope: Scope) -> Plan {
    let (entry, since, base, started) = scope_start(ai, entries, scope);
    Plan { dirs: dirs(ai), touched: touched_in(&entries[entry.min(entries.len())..], &ai.folder), since, base, started }
}

/// Reads an AI tab's review in a scope (`plan`, then `read_plan`). Runs
/// `git`; blocks.
pub fn read_tab(ai: &AiTab, entries: &[Entry], scope: Scope) -> Found {
    read_plan(plan(ai, entries, scope))
}

/// Reads everything not committed in each repository, and what was
/// committed since `since` (Unix seconds, with a reflog that goes back
/// that far): every change there is, whoever made it. Runs `git`; blocks.
pub fn read(dirs: Vec<PathBuf>, since: Option<u64>) -> Found {
    let mut found = Found::default();
    for dir in &dirs {
        if let Some(repo) = Repo::find(dir) {
            read_repo(&mut found, repo, false, since, None);
        }
    }
    found
}

/// The folder `path` is in, or the nearest one there still is above it.
fn existing_dir(path: &Path) -> Option<&Path> {
    let mut dir = if path.is_dir() { Some(path) } else { path.parent() };
    while let Some(d) = dir {
        if d.is_dir() {
            return Some(d);
        }
        dir = d.parent();
    }
    None
}

/// `path` relative to the repository's `root` (through a symbolic link
/// too, as macOS's `/tmp` is), with `/` between folders.
fn relative_to(root: &Path, path: &Path) -> Option<String> {
    let rel = match path.strip_prefix(root) {
        Ok(r) => r.to_path_buf(),
        Err(_) => {
            let dir = existing_dir(path)?;
            let real = dir.canonicalize().ok()?;
            real.join(path.strip_prefix(dir).ok()?).strip_prefix(root).ok()?.to_path_buf()
        }
    };
    let parts: Vec<String> = rel.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
    (!parts.is_empty()).then(|| parts.join("/"))
}

/// Reads what a plan says: each repository of the tab's folders, then
/// those the scope's tool calls edited files in (a repository only `cd`'d
/// into is not read), then files edited outside any repository, by folder.
/// A repository with a snapshot from the scope's start: every file that
/// differs from it, those the session did not edit in a group of their
/// own (`Change::meanwhile`); one without: only the files the session
/// edited. Runs `git`; blocks.
pub fn read_plan(plan: Plan) -> Found {
    let Plan { dirs, touched, since, base, started } = plan;
    let mut found = Found { commands: touched.commands, ..Default::default() };
    found.fallback = match &base {
        Base::None if started => Some(Fallback::Older),
        Base::Pending => Some(Fallback::Pending),
        _ => None,
    };
    let snapshots: &[RepoSnapshot] = match &base {
        Base::Taken(s) => s,
        _ => &[],
    };
    let within = |root: &Path| dirs.iter().any(|d| root.starts_with(d) || d.starts_with(root));
    // Each repository once: the tab's own first, then where files were
    // edited, each with the files edited there.
    let mut repos: Vec<(Repo, bool, Vec<String>)> = Vec::new();
    for dir in &dirs {
        if let Some(repo) = Repo::find(dir)
            && !repos.iter().any(|(r, ..)| r.root == repo.root)
        {
            repos.push((repo, true, Vec::new()));
        }
    }
    // Each folder asked once: the files of a folder are in one repository.
    let mut asked: Vec<(PathBuf, Option<Repo>)> = Vec::new();
    let mut plain: Vec<PathBuf> = Vec::new();
    for path in &touched.files {
        let Some(dir) = existing_dir(path) else { continue };
        let repo = match asked.iter().find(|(d, _)| d == dir) {
            Some((_, r)) => r.clone(),
            None => {
                let r = Repo::find(dir);
                asked.push((dir.to_path_buf(), r.clone()));
                r
            }
        };
        match repo {
            Some(repo) => {
                let at = match repos.iter().position(|(r, ..)| r.root == repo.root) {
                    Some(at) => at,
                    None => {
                        repos.push((repo, false, Vec::new()));
                        repos.len() - 1
                    }
                };
                let (root, _, edited) = &mut repos[at];
                if let Some(rel) = relative_to(&root.root, path)
                    && !edited.contains(&rel)
                {
                    edited.push(rel);
                }
            }
            None if !plain.contains(path) => plain.push(path.clone()),
            None => {}
        }
    }
    for (repo, own, edited) in repos {
        let outside = !within(&repo.root);
        let snapshot = snapshots.iter().find(|s| s.root == repo.root).filter(|s| repo.has_object(&s.tree));
        let before = (found.repos.len(), found.changes.len());
        let read = match snapshot {
            Some(s) => read_since(&mut found, &repo, s, &edited, outside).is_ok(),
            None => false,
        };
        if !read {
            // Back where it was, if reading since the snapshot failed half way.
            found.repos.truncate(before.0);
            found.changes.truncate(before.1);
            if own && matches!(base, Base::Taken(_)) {
                found.fallback = Some(Fallback::Missing);
            }
            // The tab's own (with no snapshot from then): commits since, by
            // the reflog, as they are; elsewhere, only those with files the
            // session edited.
            read_repo(&mut found, repo, outside, since, Some((&edited, own)));
            let last = found.repos.len() - 1;
            found.repos[last].only_edited = true;
        }
        // A repository elsewhere with nothing to show is left out.
        if !own && found.changes.len() == before.1 && found.repos.last().is_some_and(|r| r.commits.is_empty()) {
            found.repos.pop();
        }
    }
    for path in plain {
        let (Some(folder), Some(name)) = (path.parent(), path.file_name()) else { continue };
        let index = match found.repos.iter().position(|r| !r.git && r.repo.root == folder) {
            Some(i) => i,
            None => {
                found.repos.push(RepoReview {
                    repo: Repo { root: folder.to_path_buf() },
                    name: folder.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| folder.display().to_string()),
                    base: None,
                    commits: Vec::new(),
                    outside: !within(folder),
                    git: false,
                    only_edited: true,
                });
                found.repos.len() - 1
            }
        };
        if found.changes.len() >= MOST {
            found.cut = true;
            break;
        }
        found.changes.push(file_as_it_is(index, &path, name.to_string_lossy().into_owned()));
    }
    found
}

/// A file outside Git as it is now: its lines, all unchanged (there is
/// nothing to compare them with), or deleted when it is gone.
fn file_as_it_is(repo: usize, full: &Path, path: String) -> Change {
    let bytes = std::fs::read(full);
    let code = if bytes.is_ok() { 'M' } else { 'D' };
    let bytes = bytes.unwrap_or_default();
    if is_picture(full) {
        let hash = fingerprint("", &format!("{:x}", bytes.len()));
        let picture = PictureData::from_bytes(full, bytes);
        return Change { repo, layer: Layer::File, path, code, hunks: Vec::new(), hash, pictures: Some((None, picture)), meanwhile: false, patchable: false };
    }
    let text = String::from_utf8_lossy(&bytes).into_owned();
    let hash = fingerprint("", &text);
    // A binary file shows no lines.
    let hunks = if bytes.contains(&0) || text.is_empty() {
        Vec::new()
    } else {
        let lines: Vec<shed_git::Line> = text
            .lines()
            .take(FILE_LINES)
            .enumerate()
            .map(|(n, l)| shed_git::Line { kind: LineKind::Context, old: Some(n + 1), new: Some(n + 1), text: l.to_string(), no_newline: false })
            .collect();
        vec![Hunk { old_start: 1, old_len: lines.len(), new_start: 1, new_len: lines.len(), lines }]
    };
    Change { repo, layer: Layer::File, path, code, hunks, hash, pictures: None, meanwhile: false, patchable: false }
}

/// A change's hunks (or pictures) and fingerprint, from its two versions.
fn change_of(repo: usize, layer: Layer, path: String, code: char, old: Vec<u8>, new: Vec<u8>) -> Change {
    let at = Path::new(&path);
    let (old_text, new_text) = (String::from_utf8_lossy(&old).into_owned(), String::from_utf8_lossy(&new).into_owned());
    let (hunks, pictures) = if is_picture(at) {
        (Vec::new(), Some((PictureData::from_bytes(at, old), PictureData::from_bytes(at, new))))
    } else {
        (shed_git::diff_texts(&old_text, &new_text, 3), None)
    };
    Change { repo, layer, path, code, hash: fingerprint(&old_text, &new_text), hunks, pictures, meanwhile: false, patchable: true }
}

/// How long the review's own snapshot ("now") may take, per repository.
const NOW_TIME: std::time::Duration = std::time::Duration::from_secs(10);

/// Reads one repository's changes since its snapshot `base`: a snapshot of
/// now, every file that differs (one change each, from then to now),
/// labelled by how far it went now; commits made since. Files the session
/// did not edit (`edited`, relative) are `meanwhile`.
fn read_since(found: &mut Found, repo: &Repo, base: &RepoSnapshot, edited: &[String], outside: bool) -> shed_git::Result<()> {
    let now = repo.snapshot(&shed_git::snapshot::Limits::within(NOW_TIME))?;
    let files = repo.tree_diff(&base.tree, &now.tree)?;
    // The files the session edited first: past `MOST`, those made meanwhile go.
    let mut files = files;
    files.sort_by_key(|f| !edited.iter().any(|p| *p == f.path || f.old_path.as_ref() == Some(p)));
    if files.len() > MOST {
        files.truncate(MOST);
        found.cut = true;
    }
    let status = repo.status()?;
    let commits = repo.commits_since(&base.head).unwrap_or_default();
    // The newest commit since that changed each file.
    let range = if base.head.is_empty() { "HEAD".to_string() } else { format!("{}..HEAD", base.head) };
    let mut last_commit: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    for (hash, paths) in repo.commit_paths(&range).unwrap_or_default() {
        for p in paths {
            last_commit.entry(p).or_insert_with(|| hash.clone());
        }
    }
    let index = found.repos.len();
    let mut infos: Vec<CommitInfo> = commits.into_iter().map(|(c, pushed)| CommitInfo { hash: c.hash, short: c.short, subject: c.subject, pushed }).collect();
    // Each file's versions, and what its layer is applied to (to tell
    // whether its hunks can be staged or unstaged one by one).
    let mut specs = Vec::new();
    for f in &files {
        let old = f.old_path.as_deref().unwrap_or(&f.path);
        specs.push(format!("{}:{old}", base.tree));
        specs.push(format!("{}:{}", now.tree, f.path));
        specs.push(format!(":{}", f.path));
        specs.push(format!("HEAD:{}", f.path));
    }
    let mut blobs = repo.blobs(&specs).into_iter();
    let mut changes = Vec::new();
    for f in &files {
        let (old, new, in_index, in_head) = (blobs.next().unwrap_or_default(), blobs.next().unwrap_or_default(), blobs.next().unwrap_or_default(), blobs.next().unwrap_or_default());
        let entry = status.entries.iter().find(|e| e.path == f.path);
        // (A new folder too full to list file by file is one entry: `dir/`.)
        let untracked = entry.is_some_and(|e| e.untracked) || status.entries.iter().any(|e| e.untracked && e.path.ends_with('/') && f.path.starts_with(&e.path));
        let (layer, apply_base) = match entry {
            _ if untracked => (Layer::Unstaged { untracked: true }, None),
            Some(e) if e.worktree != '.' => (Layer::Unstaged { untracked: false }, Some(&in_index)),
            Some(e) if e.index != '.' => (Layer::Staged, Some(&in_head)),
            _ => {
                let hash = last_commit.get(&f.path).or_else(|| f.old_path.as_ref().and_then(|o| last_commit.get(o))).cloned();
                let hash = match hash {
                    Some(h) => h,
                    // HEAD went elsewhere (a reset, another branch): its commit.
                    None => {
                        if !now.head.is_empty() && !infos.iter().any(|c| c.hash == now.head) {
                            let c = repo.log(None, 1).ok().and_then(|l| l.into_iter().next());
                            infos.push(CommitInfo { hash: now.head.clone(), short: c.as_ref().map_or_else(|| now.head.chars().take(7).collect(), |c| c.short.clone()), subject: c.map(|c| c.subject).unwrap_or_default(), pushed: false });
                        }
                        now.head.clone()
                    }
                };
                let pushed = infos.iter().find(|c| c.hash == hash).is_some_and(|c| c.pushed);
                (Layer::Committed { hash, pushed }, None)
            }
        };
        let code = match f.code {
            'A' | 'M' | 'D' | 'R' => f.code,
            _ => 'M',
        };
        let patchable = apply_base.is_some_and(|b| *b == old);
        let mut c = change_of(index, layer, f.path.clone(), code, old, new);
        c.patchable = patchable;
        c.meanwhile = !edited.iter().any(|p| *p == f.path || f.old_path.as_ref() == Some(p));
        changes.push(c);
    }
    // The session's own first, then those made meanwhile; each by how far
    // it went (newest commit first), then by path.
    let rank = |c: &Change| match &c.layer {
        Layer::Unstaged { .. } => 0,
        Layer::File => 1,
        Layer::Staged => 2,
        Layer::Committed { hash, .. } => 3 + infos.iter().position(|x| x.hash == *hash).unwrap_or(infos.len()),
    };
    changes.sort_by(|a, b| (a.meanwhile, rank(a), &a.path).cmp(&(b.meanwhile, rank(b), &b.path)));
    for c in changes {
        if found.changes.len() >= MOST {
            found.cut = true;
            break;
        }
        found.changes.push(c);
    }
    let name = repo.root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    found.repos.push(RepoReview { repo: repo.clone(), name, base: Some(base.head.clone()), commits: infos, outside, git: true, only_edited: false });
    Ok(())
}

/// Reads one repository's changes into `found` (unless it is there
/// already): what is not staged, staged, then each commit since `since`
/// (with a reflog that goes back that far). `only`: just the files the
/// session edited (relative), and with `false`, just the commits that
/// changed one of them (with `true`, every commit, whole).
fn read_repo(found: &mut Found, repo: Repo, outside: bool, since: Option<u64>, only: Option<(&[String], bool)>) {
    if found.repos.iter().any(|r| r.git && r.repo.root == repo.root) {
        return;
    }
    let Found { repos, changes, cut, .. } = found;
    let index = repos.len();
    let name = repo.root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let base = since.and_then(|t| repo.head_at(t));
    let wanted = |path: &str| only.is_none_or(|(files, _)| files.iter().any(|f| f == path));
    let mut add = |layer: Layer, path: String, code: char, old: String, new: String| {
        if changes.len() >= MOST {
            *cut = true;
            return;
        }
        let at = Path::new(&path);
        let (hunks, pictures) = if is_picture(at) {
            let (before, after) = match &layer {
                Layer::Unstaged { untracked } => (if *untracked { Vec::new() } else { repo.show_bytes("", &path) }, std::fs::read(repo.root.join(&path)).unwrap_or_default()),
                Layer::Staged => (repo.show_bytes("HEAD", &path), repo.show_bytes("", &path)),
                Layer::Committed { hash, .. } => (repo.show_bytes(&format!("{hash}^"), &path), repo.show_bytes(hash, &path)),
                Layer::File => (Vec::new(), Vec::new()),
            };
            (Vec::new(), Some((PictureData::from_bytes(at, before), PictureData::from_bytes(at, after))))
        } else {
            (shed_git::diff_texts(&old, &new, 3), None)
        };
        changes.push(Change { repo: index, layer, path, code, hash: fingerprint(&old, &new), hunks, pictures, meanwhile: false, patchable: true });
    };
    if let Ok(status) = repo.status() {
        // (A new folder too full to list file by file is left out, and so is
        // a repository inside this one: it is reviewed on its own.)
        for e in status.entries.iter().filter(|e| !e.conflict && e.files == 0 && !e.path.ends_with('/') && wanted(&e.path)) {
            if e.untracked || e.worktree != '.' {
                let old = if e.untracked { String::new() } else { repo.show("", &e.path) };
                let new = std::fs::read(repo.root.join(&e.path)).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
                let code = if e.untracked { 'A' } else { e.worktree };
                add(Layer::Unstaged { untracked: e.untracked }, e.path.clone(), code, old, new);
            }
        }
        for e in status.entries.iter().filter(|e| !e.conflict && !e.untracked && e.index != '.' && wanted(&e.path)) {
            let (old, new) = (repo.show("HEAD", &e.path), repo.show("", &e.path));
            add(Layer::Staged, e.path.clone(), e.index, old, new);
        }
    }
    let mut commits = Vec::new();
    if let Some(base) = &base {
        let whole = only.is_none_or(|(_, all)| all);
        for (c, pushed) in repo.commits_since(base).unwrap_or_default() {
            let files: Vec<(char, String)> = repo.commit_files(&c.hash).unwrap_or_default().into_iter().filter(|(_, p)| whole || wanted(p)).collect();
            if !whole && files.is_empty() {
                continue;
            }
            for (code, path) in files {
                let (old, new) = (repo.show_at(&format!("{}^", c.hash), &path), repo.show_at(&c.hash, &path));
                add(Layer::Committed { hash: c.hash.clone(), pushed }, path, code, old, new);
            }
            commits.push(CommitInfo { hash: c.hash, short: c.short, subject: c.subject, pushed });
        }
    }
    repos.push(RepoReview { repo, name, base, commits, outside, git: true, only_edited: false });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn git(dir: &Path, args: &[&str]) {
        let ok = std::process::Command::new("git").arg("-C").arg(dir).args(args).output().unwrap();
        assert!(ok.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&ok.stderr));
    }

    fn now() -> u64 {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs()
    }

    /// A repository with a remote, `a.txt` committed and pushed, the reflog
    /// moved back to well before `start` (returned).
    fn repo_with_remote(dir: &Path) -> (PathBuf, u64) {
        let (work, remote) = (dir.join("work"), dir.join("remote.git"));
        std::fs::create_dir_all(&work).unwrap();
        git(dir, &["init", "-q", "--bare", "-b", "main", remote.to_str().unwrap()]);
        git(&work, &["init", "-q", "-b", "main"]);
        for (k, v) in [("user.email", "t@example.com"), ("user.name", "T"), ("commit.gpgsign", "false")] {
            git(&work, &["config", k, v]);
        }
        git(&work, &["remote", "add", "origin", remote.to_str().unwrap()]);
        std::fs::write(work.join("a.txt"), "a\n").unwrap();
        git(&work, &["add", "-A"]);
        git(&work, &["commit", "-qm", "before"]);
        git(&work, &["push", "-q", "-u", "origin", "main"]);
        // Git's record of that, from an hour before the session.
        let start = now() - 600;
        for log in [".git/logs/HEAD", ".git/logs/refs/heads/main"] {
            let path = work.join(log);
            let text = std::fs::read_to_string(&path).unwrap();
            let old = (start - 3000).to_string();
            let fixed: String = text
                .lines()
                .map(|l| {
                    let (head, tail) = l.split_once('\t').unwrap();
                    let mut parts: Vec<&str> = head.split(' ').collect();
                    let n = parts.len();
                    parts[n - 2] = &old;
                    format!("{}\t{tail}\n", parts.join(" "))
                })
                .collect();
            std::fs::write(&path, fixed).unwrap();
        }
        (work, start)
    }

    #[test]
    fn changes_are_sorted_by_how_far_they_went() {
        let dir = tempfile::tempdir().unwrap();
        let (work, start) = repo_with_remote(dir.path());
        let write = |name: &str, text: &str| std::fs::write(work.join(name), text).unwrap();
        // In the session: pushed, committed, staged, not staged.
        write("b.txt", "b\n");
        git(&work, &["add", "-A"]);
        git(&work, &["commit", "-qm", "pushed one"]);
        git(&work, &["push", "-q"]);
        write("c.txt", "c\n");
        git(&work, &["add", "-A"]);
        git(&work, &["commit", "-qm", "committed one"]);
        write("a.txt", "a, staged\n");
        git(&work, &["add", "a.txt"]);
        write("b.txt", "b, not staged\n");
        let found = read(vec![work.clone()], Some(start));
        let layers: Vec<(String, String)> = found
            .changes
            .iter()
            .map(|c| {
                let layer = match &c.layer {
                    Layer::Unstaged { .. } => "not staged".to_string(),
                    Layer::Staged => "staged".to_string(),
                    Layer::Committed { pushed, .. } => if *pushed { "pushed" } else { "committed" }.to_string(),
                    Layer::File => "file".to_string(),
                };
                (c.path.clone(), layer)
            })
            .collect();
        let want = |p: &str, l: &str| (p.to_string(), l.to_string());
        assert_eq!(layers, [want("b.txt", "not staged"), want("a.txt", "staged"), want("c.txt", "committed"), want("b.txt", "pushed")]);
        let commits: Vec<(&str, bool)> = found.repos[0].commits.iter().map(|c| (c.subject.as_str(), c.pushed)).collect();
        assert_eq!(commits, [("committed one", false), ("pushed one", true)]);
        assert_eq!(found.staged_repo().map(|r| r.root.clone()), Some(found.repos[0].repo.root.clone()));
        // Before the reflog: what is not committed only.
        let earlier = read(vec![work], Some(start - 7200));
        assert!(earlier.repos[0].base.is_none());
        assert_eq!(earlier.changes.len(), 2);
    }

    #[test]
    fn keys_stay_and_viewed_follows_the_content() {
        let dir = tempfile::tempdir().unwrap();
        let (work, _) = repo_with_remote(dir.path());
        std::fs::write(work.join("a.txt"), "a, changed\n").unwrap();
        std::fs::write(work.join("new.txt"), "new\n").unwrap();
        // The same folder twice (and a folder outside Git) reads one repository.
        let found = read(vec![work.clone(), work.join("."), dir.path().to_path_buf()], None);
        assert_eq!(found.repos.len(), 1);
        let paths: Vec<&str> = found.changes.iter().map(|c| c.path.as_str()).collect();
        assert_eq!(paths, ["a.txt", "new.txt"]);
        assert_eq!(found.changes[1].layer, Layer::Unstaged { untracked: true });
        let a = &found.changes[0];
        let key = found.key(a);
        assert!(key.ends_with("|worktree|a.txt"));
        // Read again: the same keys and fingerprints.
        let again = read(vec![work.clone()], None);
        assert_eq!(again.key(&again.changes[0]), key);
        assert_eq!(again.changes[0].hash, a.hash);
        // Viewed as it is now; changed since, not viewed any more.
        let mut viewed = Vec::new();
        set_viewed(&mut viewed, &key, &a.hash, true);
        assert!(found.is_viewed(a, &viewed));
        assert!(!found.is_viewed(&found.changes[1], &viewed));
        std::fs::write(work.join("a.txt"), "a, changed again\n").unwrap();
        let later = read(vec![work], None);
        assert_eq!(later.key(&later.changes[0]), key);
        assert_ne!(later.changes[0].hash, a.hash);
        assert!(!later.is_viewed(&later.changes[0], &viewed));
        set_viewed(&mut viewed, &key, &a.hash, false);
        assert!(viewed.is_empty());
        assert_eq!(fingerprint("a", "b"), fingerprint("a", "b"));
        assert_ne!(fingerprint("a", "b"), fingerprint("ab", ""));
    }

    #[test]
    fn explanations_fit_the_budget_and_come_back_by_key() {
        let dir = tempfile::tempdir().unwrap();
        let (work, _) = repo_with_remote(dir.path());
        // Three new files of 1000 lines, one changed by a line.
        let long: String = (0..1000).map(|n| format!("line {n}\n")).collect();
        for name in ["x.txt", "y.txt", "z.txt"] {
            std::fs::write(work.join(name), &long).unwrap();
        }
        std::fs::write(work.join("a.txt"), "b\n").unwrap();
        let found = read(vec![work], None);
        assert_eq!(found.changes.len(), 4);
        let request = found.explain_request(&[0, 1, 2, 3, 99]);
        assert_eq!(request.files.len(), 4);
        assert_eq!(request.files[0].path, "a.txt");
        assert_eq!(request.files[0].state, "not staged");
        assert_eq!(request.files[0].diff, "-a\n+b\n");
        for f in &request.files[1..] {
            assert_eq!(f.diff.lines().count(), EXPLAIN_FILE_LINES);
        }
        assert_eq!(request.keys(), found.changes.iter().map(|c| found.key(c)).collect::<Vec<_>>());
        // A small budget is shared out in order.
        let mut many = Found { repos: found.repos.clone(), ..Default::default() };
        for _ in 0..(EXPLAIN_LINES / EXPLAIN_FILE_LINES + 3) {
            many.changes.push(found.changes[1].clone());
        }
        let request = many.explain_request(&(0..many.changes.len()).collect::<Vec<_>>());
        let total: usize = request.files.iter().map(|f| f.diff.lines().count()).sum();
        assert_eq!(total, EXPLAIN_LINES);
        assert!(request.files.last().unwrap().diff.is_empty());
        // Answers kept by key, in place of earlier ones; an earlier version's shows as such.
        let request = found.explain_request(&[0, 1]);
        let kept = request.answered(vec![(1, "Why y".into()), (0, "Why a".into()), (7, "nothing".into())]);
        let mut explained = vec![(found.key(&found.changes[0]), "old".to_string(), "Before".to_string())];
        keep_explained(&mut explained, &kept);
        assert_eq!(explained.len(), 2);
        assert_eq!(found.explanation(&found.changes[0], &explained), Some(("Why a".to_string(), true)));
        assert_eq!(found.explanation(&found.changes[2], &explained), None);
        explained[1].1 = "earlier".into();
        assert_eq!(found.explanation(&found.changes[0], &explained), Some(("Why a".to_string(), false)));
    }

    fn tool(name: &str, file: Option<&Path>, detail: &str, error: bool) -> Entry {
        Entry::Tool(shed_ai::Tool { name: name.into(), file: file.map(|f| f.display().to_string()), detail: detail.into(), error, ..Default::default() })
    }

    fn prompt(at: u64) -> Entry {
        Entry::User { text: "go".into(), images: 0, at, pictures: Vec::new(), uuid: String::new() }
    }

    #[test]
    fn commands_tell_where_they_go() {
        use shed_ai::touched::command_of;
        let folder = Path::new("/w/app");
        let dirs = command_dirs("cd /w/other && make; git -C ../lib status | head\n(cd sub; ls) && cd \"$(pwd)\" && pushd ~/x", folder);
        let home = PathBuf::from(std::env::var_os("HOME").unwrap());
        assert_eq!(dirs, [PathBuf::from("/w/other"), folder.join("../lib"), folder.join("sub"), home.join("x")]);
        assert_eq!(command_of("ls -la\n\n# List the files"), "ls -la");
        assert!(command_dirs("cargo build", folder).is_empty());
    }

    /// A plan with no snapshot, as for a turn from before snapshots.
    fn older(dirs: Vec<PathBuf>, touched: Touched, since: Option<u64>) -> Plan {
        Plan { dirs, touched, since, base: Base::None, started: true }
    }

    #[test]
    fn changes_elsewhere_come_in_from_the_tool_calls() {
        let dir = tempfile::tempdir().unwrap();
        let (work, start) = repo_with_remote(&dir.path().join("w"));
        // Another repository, edited; one whose commit a command made (only
        // cd'd into: not read); one only looked at; one an edit failed in.
        let (other, _) = repo_with_remote(&dir.path().join("o"));
        std::fs::write(other.join("b.txt"), "b\n").unwrap();
        std::fs::write(other.join("not-ours.txt"), "someone else's\n").unwrap();
        let (third, _) = repo_with_remote(&dir.path().join("t"));
        std::fs::write(third.join("c.txt"), "c\n").unwrap();
        git(&third, &["add", "-A"]);
        git(&third, &["commit", "-qm", "made by a command"]);
        let (clean, _) = repo_with_remote(&dir.path().join("c"));
        let (failed, _) = repo_with_remote(&dir.path().join("f"));
        std::fs::write(failed.join("old.txt"), "there before\n").unwrap();
        // A repository inside the tab's folder (its own), and files outside Git.
        let nested = work.join("vendor/lib");
        std::fs::create_dir_all(&nested).unwrap();
        git(&nested, &["init", "-q", "-b", "main"]);
        std::fs::write(nested.join("n.txt"), "n\n").unwrap();
        let notes = dir.path().join("notes");
        std::fs::create_dir_all(&notes).unwrap();
        std::fs::write(notes.join("todo.md"), "one\ntwo\n").unwrap();
        std::fs::write(work.join("a.txt"), "a, changed\n").unwrap();
        // Not edited by the session: not listed (no snapshot to tell).
        std::fs::write(work.join("untouched.txt"), "who knows\n").unwrap();

        let entries = vec![
            prompt(start + 10),
            tool("Edit", Some(&work.join("a.txt")), "", false),
            tool("Write", Some(&other.join("b.txt")), "", false),
            tool("Write", Some(&other.join("b.txt")), "", false),
            tool("Edit", Some(&nested.join("n.txt")), "", false),
            tool("Write", Some(&notes.join("todo.md")), "", false),
            tool("Write", Some(&notes.join("gone.md")), "", false),
            tool("Bash", None, &format!("cd {} && git commit -qm x\n\n# Commit", third.display()), false),
            tool("Bash", None, &format!("git -C {} status", clean.display()), false),
            tool("Edit", Some(&failed.join("old.txt")), "", true),
            tool("Read", Some(&clean.join("a.txt")), "", false),
        ];
        let touched = touched(&entries, Scope::Session, &work);
        assert_eq!(touched.dirs, [third.clone(), clean.clone()]);
        assert_eq!(touched.files.len(), 5, "{touched:?}");
        assert!(touched.commands);
        let found = read_plan(older(vec![work.clone()], touched, Some(start)));
        assert_eq!(found.fallback, Some(Fallback::Older));
        assert_eq!(found.note(Scope::Turn), Some("Older turn: only files Claude edited itself are shown"));
        let repos: Vec<(PathBuf, bool, bool)> = found.repos.iter().map(|r| (r.repo.root.clone(), r.outside, r.git)).collect();
        let canon = |p: &Path| p.canonicalize().unwrap();
        // (Only cd'd into, or only looked at: not there.)
        let want = [(canon(&work), false, true), (canon(&other), true, true), (canon(&nested), false, true), (notes.clone(), true, false)];
        assert_eq!(repos.len(), want.len(), "{repos:?}");
        for ((root, outside, git), (w_root, w_outside, w_git)) in repos.iter().zip(&want) {
            assert_eq!((canon(root), outside, git), (w_root.clone(), w_outside, w_git));
        }
        // Each with only the files the session edited.
        let paths = |repo: usize| found.changes.iter().filter(|c| c.repo == repo).map(|c| c.path.as_str()).collect::<Vec<_>>();
        assert_eq!(paths(0), ["a.txt"]);
        assert_eq!(paths(1), ["b.txt"]);
        assert!(found.repos[1].only_edited);
        // Files outside Git: as they are now, or gone.
        let files: Vec<(&str, char, usize, &Layer)> = found.changes.iter().filter(|c| c.repo == 3).map(|c| (c.path.as_str(), c.code, c.hunks.iter().map(|h| h.lines.len()).sum(), &c.layer)).collect();
        assert_eq!(files, [("todo.md", 'M', 2, &Layer::File), ("gone.md", 'D', 0, &Layer::File)]);
        assert!(found.key(found.changes.iter().find(|c| c.path == "todo.md").unwrap()).ends_with("|file|todo.md"));
        // A request to explain says where it is.
        let i = found.changes.iter().position(|c| c.path == "todo.md").unwrap();
        assert_eq!(found.explain_request(&[i]).files[0].state, "not in a Git repository: its contents now");

        // This turn: only what the last prompt's calls touched.
        let mut turns = entries.clone();
        turns.push(prompt(start + 20));
        turns.push(tool("Write", Some(&other.join("b.txt")), "", false));
        let touched = super::touched(&turns, Scope::Turn, &work);
        assert_eq!((touched.files, touched.dirs, touched.commands), (vec![other.join("b.txt")], Vec::new(), false));
    }

    /// A snapshot of `root` now, as the keeper takes one as a turn begins.
    fn snapshot(roots: &[&Path], uuid: &str, at: u64, first: bool) -> TurnSnapshot {
        let repos = roots
            .iter()
            .map(|root| {
                let repo = Repo::find(root).unwrap();
                let s = repo.snapshot(&shed_git::snapshot::Limits::within(std::time::Duration::from_secs(20))).unwrap();
                RepoSnapshot { root: repo.root, head: s.head, tree: s.tree }
            })
            .collect();
        TurnSnapshot { at, uuid: uuid.into(), session: "s".into(), prompt: true, first, pending: false, repos }
    }

    fn said(uuid: &str, at: u64) -> Entry {
        Entry::User { text: "go".into(), images: 0, at, pictures: Vec::new(), uuid: uuid.into() }
    }

    fn listed(found: &Found) -> Vec<(String, &'static str, bool)> {
        found
            .changes
            .iter()
            .map(|c| {
                let layer = match &c.layer {
                    Layer::Unstaged { untracked: true } => "new",
                    Layer::Unstaged { .. } => "not staged",
                    Layer::Staged => "staged",
                    Layer::Committed { pushed: true, .. } => "pushed",
                    Layer::Committed { .. } => "committed",
                    Layer::File => "file",
                };
                (c.path.clone(), layer, c.meanwhile)
            })
            .collect()
    }

    fn mine(path: &str, layer: &'static str) -> (String, &'static str, bool) {
        (path.to_string(), layer, false)
    }

    fn theirs(path: &str, layer: &'static str) -> (String, &'static str, bool) {
        (path.to_string(), layer, true)
    }

    #[test]
    fn this_turn_and_this_session_start_at_their_snapshots() {
        let dir = tempfile::tempdir().unwrap();
        let (work, start) = repo_with_remote(dir.path());
        let ai = |snapshots: Vec<TurnSnapshot>| AiTab { folder: work.clone(), session: Some("s".into()), snapshots, ..Default::default() };
        // Something not committed from before the session: in neither.
        std::fs::write(work.join("before.txt"), "from before\n").unwrap();
        // Turn 1: Claude changes a.txt.
        let first = snapshot(&[&work], "u1", start + 10, true);
        std::fs::write(work.join("a.txt"), "a, by Claude\n").unwrap();
        let mut entries = vec![said("u1", start + 10), tool("Edit", Some(&work.join("a.txt")), "", false)];
        // Turn 2: Claude writes b.txt and commits c.txt; a.txt is
        // committed and changed again (once, as it is now); another session
        // changes d.txt meanwhile.
        let second = snapshot(&[&work], "u2", start + 20, false);
        let snapshots = vec![first, second];
        entries.push(said("u2", start + 20));
        std::fs::write(work.join("b.txt"), "b\n").unwrap();
        std::fs::write(work.join("c.txt"), "c\n").unwrap();
        git(&work, &["add", "c.txt", "a.txt"]);
        git(&work, &["commit", "-qm", "c and a"]);
        std::fs::write(work.join("a.txt"), "a, by Claude, again\n").unwrap();
        std::fs::write(work.join("d.txt"), "d, by someone else\n").unwrap();
        for f in ["b.txt", "c.txt", "a.txt"] {
            entries.push(tool("Write", Some(&work.join(f)), "", false));
        }

        let turn = read_tab(&ai(snapshots.clone()), &entries, Scope::Turn);
        assert_eq!(turn.fallback, None);
        assert_eq!(listed(&turn), [mine("a.txt", "not staged"), mine("b.txt", "new"), mine("c.txt", "committed"), theirs("d.txt", "new")]);
        // a.txt from where the turn began: Claude's first change before it.
        let a = &turn.changes[0];
        let removed: Vec<&str> = a.hunks.iter().flat_map(|h| &h.lines).filter(|l| l.kind == LineKind::Removed).map(|l| l.text.as_str()).collect();
        assert_eq!(removed, ["a, by Claude"]);
        assert!(a.patchable, "the turn began where the index is now: hunk by hunk");
        assert_eq!(turn.changes[1].layer, Layer::Unstaged { untracked: true });
        // The commit is listed, its files once.
        assert_eq!(turn.repos[0].commits.iter().map(|c| c.subject.as_str()).collect::<Vec<_>>(), ["c and a"]);
        assert_eq!(turn.meanwhile_title(), MEANWHILE);

        let session = read_tab(&ai(snapshots.clone()), &entries, Scope::Session);
        assert_eq!(listed(&session), [mine("a.txt", "not staged"), mine("b.txt", "new"), mine("c.txt", "committed"), theirs("d.txt", "new")]);
        let removed: Vec<&str> = session.changes[0].hunks.iter().flat_map(|h| &h.lines).filter(|l| l.kind == LineKind::Removed).map(|l| l.text.as_str()).collect();
        assert_eq!(removed, ["a"], "from before the session");
        assert!(!session.changes[0].patchable, "committed in between: not staged hunk by hunk");
        assert_ne!(session.changes[0].hash, turn.changes[0].hash);
        // Read again: the same fingerprints (Viewed marks stay).
        assert_eq!(read_tab(&ai(snapshots.clone()), &entries, Scope::Session).changes[0].hash, session.changes[0].hash);

        // Another turn that changes nothing: this turn shows only what
        // changed meanwhile, the session all of it.
        let third = snapshot(&[&work], "u3", start + 30, false);
        let mut later = snapshots.clone();
        later.push(third);
        entries.push(said("u3", start + 30));
        entries.push(tool("Bash", None, "ls", false));
        std::fs::write(work.join("d.txt"), "d, changed again\n").unwrap();
        let turn = read_tab(&ai(later.clone()), &entries, Scope::Turn);
        assert_eq!(listed(&turn), [theirs("d.txt", "new")]);
        assert_eq!(turn.meanwhile_title(), MEANWHILE_BY_COMMAND, "a command ran in the turn");
        assert_eq!(read_tab(&ai(later), &entries, Scope::Session).changes.len(), 4);
    }

    #[test]
    fn repositories_elsewhere_only_where_files_were_edited() {
        let dir = tempfile::tempdir().unwrap();
        let (work, start) = repo_with_remote(&dir.path().join("w"));
        let (cd, _) = repo_with_remote(&dir.path().join("cd"));
        let (edited, _) = repo_with_remote(&dir.path().join("e"));
        std::fs::write(cd.join("dirty.txt"), "someone's\n").unwrap();
        std::fs::write(edited.join("dirty.txt"), "someone's\n").unwrap();
        let ai = AiTab { folder: work.clone(), session: Some("s".into()), snapshots: vec![snapshot(&[&work], "u1", start + 10, true)], ..Default::default() };
        std::fs::write(edited.join("mine.txt"), "mine\n").unwrap();
        let entries = vec![
            said("u1", start + 10),
            tool("Bash", None, &format!("cd {} && ls", cd.display()), false),
            tool("Write", Some(&edited.join("mine.txt")), "", false),
        ];
        let found = read_tab(&ai, &entries, Scope::Turn);
        let names: Vec<&str> = found.repos.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, ["work", "work"], "the tab's own, and the one edited in (both named work); the one cd'd into is not there");
        assert_eq!(found.repos[1].repo.root, edited.canonicalize().unwrap());
        assert!(found.repos[1].only_edited && !found.repos[0].only_edited);
        assert_eq!(listed(&found), [mine("mine.txt", "new")]);
        assert_eq!(found.fallback, None);
    }

    #[test]
    fn without_a_snapshot_the_review_says_so_and_shows_less() {
        let dir = tempfile::tempdir().unwrap();
        let (work, start) = repo_with_remote(dir.path());
        std::fs::write(work.join("a.txt"), "a, by Claude\n").unwrap();
        std::fs::write(work.join("other.txt"), "someone's\n").unwrap();
        let entries = vec![said("u1", start + 10), tool("Edit", Some(&work.join("a.txt")), "", false)];
        let with = |snapshots: Vec<TurnSnapshot>| read_tab(&AiTab { folder: work.clone(), session: Some("s".into()), snapshots, ..Default::default() }, &entries, Scope::Session);
        // Older: none at all.
        let found = with(Vec::new());
        assert_eq!((found.fallback, listed(&found)), (Some(Fallback::Older), vec![mine("a.txt", "not staged")]));
        assert_eq!(found.note(Scope::Session), Some("Older session: only files Claude edited itself are shown"));
        // Still being taken.
        let pending = TurnSnapshot { at: start + 10, uuid: "u1".into(), prompt: true, pending: true, ..Default::default() };
        assert_eq!(with(vec![pending]).fallback, Some(Fallback::Pending));
        // Taken, but not of this repository, or dropped by `git gc` since.
        let none = TurnSnapshot { at: start + 10, uuid: "u1".into(), prompt: true, ..Default::default() };
        assert_eq!(with(vec![none.clone()]).fallback, Some(Fallback::Missing));
        let root = Repo::find(&work).unwrap().root;
        let gone = TurnSnapshot { repos: vec![RepoSnapshot { root, head: String::new(), tree: "0123456789abcdef0123456789abcdef01234567".into() }], ..none };
        let found = with(vec![gone]);
        assert_eq!((found.fallback, listed(&found)), (Some(Fallback::Missing), vec![mine("a.txt", "not staged")]));
        // Matched by time when the id differs (a copy of the session).
        let by_time = TurnSnapshot { uuid: "other".into(), ..snapshot(&[&work], "x", start + 12, true) };
        assert_eq!(with(vec![by_time]).fallback, None);
        // Nothing said yet: nothing to say.
        let empty = read_tab(&AiTab { folder: work.clone(), ..Default::default() }, &[], Scope::Turn);
        assert_eq!(empty.fallback, None);
    }

    #[test]
    fn a_turn_claude_began_by_itself_is_this_turn() {
        let dir = tempfile::tempdir().unwrap();
        let (work, start) = repo_with_remote(dir.path());
        let first = snapshot(&[&work], "u1", start + 10, true);
        std::fs::write(work.join("a.txt"), "a, in the first turn\n").unwrap();
        // A wake-up, later: its own snapshot, then its edit.
        let woke = TurnSnapshot { uuid: String::new(), prompt: false, first: false, ..snapshot(&[&work], "", start + 40, false) };
        std::fs::write(work.join("b.txt"), "b, after waking up\n").unwrap();
        let mut late_tool = tool("Write", Some(&work.join("b.txt")), "", false);
        if let Entry::Tool(t) = &mut late_tool {
            t.at = start + 41;
        }
        let mut early_tool = tool("Edit", Some(&work.join("a.txt")), "", false);
        if let Entry::Tool(t) = &mut early_tool {
            t.at = start + 11;
        }
        let entries = vec![said("u1", start + 10), early_tool, Entry::Notice { text: "Done".into(), error: false, at: start + 12 }, late_tool];
        let ai = AiTab { folder: work.clone(), session: Some("s".into()), snapshots: vec![first, woke.clone()], ..Default::default() };
        assert_eq!(listed(&read_tab(&ai, &entries, Scope::Turn)), [mine("b.txt", "new")]);
        assert_eq!(listed(&read_tab(&ai, &entries, Scope::Session)), [mine("a.txt", "not staged"), mine("b.txt", "new")]);
        // Another session's wake-up is not this one's turn.
        let elsewhere = AiTab { snapshots: vec![ai.snapshots[0].clone(), TurnSnapshot { session: "other".into(), ..woke }], ..ai };
        assert_eq!(listed(&read_tab(&elsewhere, &entries, Scope::Turn)), [mine("a.txt", "not staged"), mine("b.txt", "new")]);
    }

    #[test]
    fn threads_are_kept_by_file_and_for_all() {
        let dir = tempfile::tempdir().unwrap();
        let (work, _) = repo_with_remote(dir.path());
        std::fs::write(work.join("a.txt"), "a, staged\n").unwrap();
        git(&work, &["add", "a.txt"]);
        std::fs::write(work.join("a.txt"), "a, and more\n").unwrap();
        std::fs::write(work.join("b.txt"), "b\n").unwrap();
        let found = read(vec![work], None);
        // a.txt twice (not staged, staged): one file, one thread.
        let a = found.file_key(&found.changes[0]);
        assert!(a.ends_with("|a.txt"));
        for c in &found.changes {
            assert_eq!(file_key_of(&found.key(c)), Some(found.file_key(c)));
        }
        assert_eq!(file_key_of("/w|commit abc|src/x.rs").as_deref(), Some("/w|src/x.rs"));
        assert_eq!(file_key_of("nonsense"), None);
        assert_eq!(found.about(&a).len(), 2);
        assert_eq!(found.about(ALL).len(), 3);
        let asked = vec![(a.clone(), "Why?".to_string(), "Because.".to_string()), (ALL.to_string(), "All?".into(), "Yes.".into()), (a.clone(), "And?".into(), "More.".into())];
        assert_eq!(thread(&asked, &a), [("Why?".to_string(), "Because.".to_string()), ("And?".into(), "More.".into())]);
        assert_eq!(thread(&asked, ALL).len(), 1);
    }

    #[test]
    fn scopes_start_at_prompts() {
        let user = |at: u64| Entry::User { text: String::new(), images: 0, at, pictures: Vec::new(), uuid: String::new() };
        let entries = vec![user(0), user(100), Entry::Notice { text: String::new(), error: false, at: 0 }, user(200)];
        assert_eq!(review_since(&entries, Scope::Session), Some(100));
        assert_eq!(review_since(&entries, Scope::Turn), Some(200));
        assert_eq!(review_since(&[], Scope::Turn), None);
    }
}

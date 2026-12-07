//! Reviewing what Claude did in an AI tab, as data: every change in the
//! repositories it works in, and in those it changed files of elsewhere
//! (found in the conversation's tool calls: `touched`), sorted by how far
//! it went (not staged, staged, committed, pushed), each with its diff, a
//! key and a fingerprint for its Viewed mark, and explanations asked of a
//! copy of the session. Files it changed outside any repository are listed
//! as they are now. For this turn, or the whole session: where the branch
//! was then comes from Git's reflog. No UI and no threads: callers run
//! `read_tab` and `ExplainRequest::ask` where blocking is fine, and draw or
//! send what they return.

use std::path::{Path, PathBuf};

use shed_ai::Entry;
use shed_ai::aside::ToExplain;
use shed_git::{Hunk, LineKind, Repo};
use shed_model::AiTab;
use shed_project::picture::{PictureData, is_picture};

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
}

impl Change {
    /// What its Viewed mark and explanation are kept under: the repository,
    /// the layer and the path.
    pub fn key(&self, root: &Path) -> String {
        let layer = match &self.layer {
            Layer::Unstaged { .. } => "worktree".to_string(),
            Layer::Staged => "index".to_string(),
            Layer::Committed { hash, .. } => format!("commit {hash}"),
            Layer::File => "file".to_string(),
        };
        format!("{}|{layer}|{}", root.display(), self.path)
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
}

/// What reading the repositories found.
#[derive(Clone, Debug, Default)]
pub struct Found {
    pub repos: Vec<RepoReview>,
    pub changes: Vec<Change>,
    /// More changes than were read (`MOST`).
    pub cut: bool,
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
    /// key), or every one (`ALL`).
    pub fn about(&self, about: &str) -> Vec<usize> {
        (0..self.changes.len()).filter(|&i| about == ALL || self.file_key(&self.changes[i]) == about).collect()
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

/// Where the conversation changed things, from its tool calls (a
/// sub-agent's too) in the scope: files edited or written, and folders its
/// commands went into (`cd`, `git -C`), where that can be told.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Touched {
    pub files: Vec<PathBuf>,
    pub dirs: Vec<PathBuf>,
}

/// What the tool calls in the scope touched (`Turn`: since the last
/// prompt), absolute (relative ones are taken from `folder`).
pub fn touched(entries: &[Entry], scope: Scope, folder: &Path) -> Touched {
    let start = match scope {
        Scope::Turn => entries.iter().rposition(|e| matches!(e, Entry::User { .. })).unwrap_or(0),
        Scope::Session => 0,
    };
    let mut found = Touched::default();
    fn walk(entries: &[Entry], folder: &Path, found: &mut Touched) {
        for e in entries {
            let Entry::Tool(t) = e else { continue };
            if let Some(run) = &t.run {
                walk(&run.steps, folder, found);
            }
            if t.error {
                continue;
            }
            match t.name.as_str() {
                "Edit" | "MultiEdit" | "Write" | "NotebookEdit" => {
                    if let Some(file) = t.file.as_deref().filter(|f| !f.is_empty()) {
                        let path = absolute(file, folder);
                        if !found.files.contains(&path) {
                            found.files.push(path);
                        }
                    }
                }
                "Bash" => {
                    for dir in command_dirs(command_of(&t.detail), folder) {
                        if !found.dirs.contains(&dir) {
                            found.dirs.push(dir);
                        }
                    }
                }
                _ => {}
            }
        }
    }
    walk(&entries[start.min(entries.len())..], folder, &mut found);
    found
}

/// A Bash call's command, from its detail (where its description follows
/// after a blank line, as a comment).
fn command_of(detail: &str) -> &str {
    match detail.rfind("\n\n# ") {
        Some(at) => &detail[..at],
        None => detail,
    }
}

/// `~`, `$HOME` and relative paths made absolute.
fn absolute(path: &str, folder: &Path) -> PathBuf {
    let home = || std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    let path = if path == "~" || path == "$HOME" {
        home()
    } else if let Some(rest) = path.strip_prefix("~/").or_else(|| path.strip_prefix("$HOME/")) {
        home().join(rest)
    } else {
        PathBuf::from(path)
    };
    if path.is_absolute() { path } else { folder.join(path) }
}

/// The folders a shell command goes into, as far as can be told from its
/// text: `cd DIR` and `pushd DIR` at the start of a step, `git -C DIR`.
pub fn command_dirs(command: &str, folder: &Path) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    for step in command.split(['\n', ';', '&', '|', '(', ')']) {
        let words: Vec<String> = step.split_whitespace().map(|w| w.trim_matches(|c| c == '"' || c == '\'').to_string()).collect();
        let Some(first) = words.first() else { continue };
        let dir = match first.as_str() {
            "cd" | "pushd" => words.get(1).filter(|w| !w.starts_with('-')).cloned(),
            "git" => words.iter().position(|w| w == "-C").and_then(|i| words.get(i + 1)).cloned(),
            _ => None,
        };
        if let Some(dir) = dir.filter(|d| !d.is_empty() && !d.contains('$') || d.starts_with("$HOME")) {
            let dir = absolute(&dir, folder);
            if !dirs.contains(&dir) {
                dirs.push(dir);
            }
        }
    }
    dirs
}

/// Reads an AI tab's review in a scope: its folders' repositories, then
/// those the conversation changed things in elsewhere (and files it changed
/// outside Git). Runs `git`; blocks.
pub fn read_tab(ai: &AiTab, entries: &[Entry], scope: Scope) -> Found {
    read_with(dirs(ai), touched(entries, scope, &ai.folder), review_since(entries, scope))
}

/// Reads what changed in each repository since `since` (Unix seconds):
/// what is not staged, staged, then each commit since (with `since`, and a
/// reflog that goes back that far). Runs `git`; blocks.
pub fn read(dirs: Vec<PathBuf>, since: Option<u64>) -> Found {
    read_with(dirs, Touched::default(), since)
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

/// `read`, then the repositories `touched` names that `dirs` do not
/// (those with nothing to show left out), then the files it names outside
/// any repository, by folder.
pub fn read_with(dirs: Vec<PathBuf>, touched: Touched, since: Option<u64>) -> Found {
    let mut found = Found::default();
    let within = |root: &Path| dirs.iter().any(|d| root.starts_with(d) || d.starts_with(root));
    for dir in &dirs {
        if let Some(repo) = Repo::find(dir) {
            read_repo(&mut found, repo, false, since);
        }
    }
    // Each folder asked once: the files of a folder are in one repository.
    let mut asked: Vec<(PathBuf, Option<Repo>)> = Vec::new();
    let mut repo_of = |dir: &Path| -> Option<Repo> {
        if let Some((_, r)) = asked.iter().find(|(d, _)| d == dir) {
            return r.clone();
        }
        let r = Repo::find(dir);
        asked.push((dir.to_path_buf(), r.clone()));
        r
    };
    let mut plain: Vec<PathBuf> = Vec::new();
    let mut read_roots: Vec<PathBuf> = found.repos.iter().map(|r| r.repo.root.clone()).collect();
    let places = touched.files.iter().map(|f| (f, true)).chain(touched.dirs.iter().map(|d| (d, false)));
    for (path, is_file) in places {
        let Some(dir) = existing_dir(path) else { continue };
        match repo_of(dir) {
            Some(repo) => {
                if !read_roots.contains(&repo.root) {
                    read_roots.push(repo.root.clone());
                    let outside = !within(&repo.root);
                    let before = found.changes.len();
                    read_repo(&mut found, repo, outside, since);
                    // Gone again if nothing there is in the review.
                    if found.changes.len() == before && found.repos.last().is_some_and(|r| r.commits.is_empty()) {
                        found.repos.pop();
                    }
                }
            }
            // A command's folder outside Git tells nothing of its files.
            None if is_file && !plain.contains(path) => plain.push(path.clone()),
            None => {}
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
        return Change { repo, layer: Layer::File, path, code, hunks: Vec::new(), hash, pictures: Some((None, picture)) };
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
    Change { repo, layer: Layer::File, path, code, hunks, hash, pictures: None }
}

/// Reads one repository's changes since `since` into `found` (unless it is
/// there already).
fn read_repo(found: &mut Found, repo: Repo, outside: bool, since: Option<u64>) {
    if found.repos.iter().any(|r| r.git && r.repo.root == repo.root) {
        return;
    }
    let Found { repos, changes, cut } = found;
    let index = repos.len();
    let name = repo.root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let base = since.and_then(|t| repo.head_at(t));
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
        changes.push(Change { repo: index, layer, path, code, hash: fingerprint(&old, &new), hunks, pictures });
    };
    if let Ok(status) = repo.status() {
        // (A new folder too full to list file by file is left out, and so is
        // a repository inside this one: it is reviewed on its own.)
        for e in status.entries.iter().filter(|e| !e.conflict && e.files == 0 && !e.path.ends_with('/')) {
            if e.untracked || e.worktree != '.' {
                let old = if e.untracked { String::new() } else { repo.show("", &e.path) };
                let new = std::fs::read(repo.root.join(&e.path)).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
                let code = if e.untracked { 'A' } else { e.worktree };
                add(Layer::Unstaged { untracked: e.untracked }, e.path.clone(), code, old, new);
            }
        }
        for e in status.entries.iter().filter(|e| !e.conflict && !e.untracked && e.index != '.') {
            let (old, new) = (repo.show("HEAD", &e.path), repo.show("", &e.path));
            add(Layer::Staged, e.path.clone(), e.index, old, new);
        }
    }
    let mut commits = Vec::new();
    if let Some(base) = &base {
        for (c, pushed) in repo.commits_since(base).unwrap_or_default() {
            for (code, path) in repo.commit_files(&c.hash).unwrap_or_default() {
                let (old, new) = (repo.show_at(&format!("{}^", c.hash), &path), repo.show_at(&c.hash, &path));
                add(Layer::Committed { hash: c.hash.clone(), pushed }, path, code, old, new);
            }
            commits.push(CommitInfo { hash: c.hash, short: c.short, subject: c.subject, pushed });
        }
    }
    repos.push(RepoReview { repo, name, base, commits, outside, git: true });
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
        let folder = Path::new("/w/app");
        let dirs = command_dirs("cd /w/other && make; git -C ../lib status | head\n(cd sub; ls) && cd \"$(pwd)\" && pushd ~/x", folder);
        let home = PathBuf::from(std::env::var_os("HOME").unwrap());
        assert_eq!(dirs, [PathBuf::from("/w/other"), folder.join("../lib"), folder.join("sub"), home.join("x")]);
        assert_eq!(command_of("ls -la\n\n# List the files"), "ls -la");
        assert!(command_dirs("cargo build", folder).is_empty());
    }

    #[test]
    fn changes_elsewhere_come_in_from_the_tool_calls() {
        let dir = tempfile::tempdir().unwrap();
        let (work, start) = repo_with_remote(&dir.path().join("w"));
        // Another repository, edited; one whose commit a command made; one
        // only looked at (nothing to show); one an edit failed in.
        let (other, _) = repo_with_remote(&dir.path().join("o"));
        std::fs::write(other.join("b.txt"), "b\n").unwrap();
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
        let found = read_with(vec![work.clone()], touched, Some(start));
        let repos: Vec<(PathBuf, bool, bool)> = found.repos.iter().map(|r| (r.repo.root.clone(), r.outside, r.git)).collect();
        let canon = |p: &Path| p.canonicalize().unwrap();
        let want = [(canon(&work), false, true), (canon(&other), true, true), (canon(&nested), false, true), (canon(&third), true, true), (notes.clone(), true, false)];
        assert_eq!(repos.len(), want.len(), "{repos:?}");
        for ((root, outside, git), (w_root, w_outside, w_git)) in repos.iter().zip(&want) {
            assert_eq!((canon(root), outside, git), (w_root.clone(), w_outside, w_git));
        }
        // The tab's own repository once, with its own change.
        assert_eq!(found.changes.iter().filter(|c| c.repo == 0).map(|c| c.path.as_str()).collect::<Vec<_>>(), ["a.txt"]);
        // The command's commit, by the same reflog as the tab's own.
        assert_eq!(found.repos[3].commits.iter().map(|c| c.subject.as_str()).collect::<Vec<_>>(), ["made by a command"]);
        // Files outside Git: as they are now, or gone.
        let files: Vec<(&str, char, usize, &Layer)> = found.changes.iter().filter(|c| c.repo == 4).map(|c| (c.path.as_str(), c.code, c.hunks.iter().map(|h| h.lines.len()).sum(), &c.layer)).collect();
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
        assert_eq!((touched.files, touched.dirs), (vec![other.join("b.txt")], Vec::new()));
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

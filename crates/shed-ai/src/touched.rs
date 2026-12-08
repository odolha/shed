//! Where a conversation changed things, from its tool calls: files edited
//! or written, folders its commands went into (`cd`, `git -C`), and whether
//! it ran commands at all (whose changes cannot be told from their text).
//! The review (`shed-review`) lists what changed there; the keeper takes
//! snapshots of those repositories as turns begin.

use std::path::{Path, PathBuf};

use crate::Entry;

/// What a conversation's tool calls (a sub-agent's too) touched.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Touched {
    /// Files edited or written (Edit, MultiEdit, Write, NotebookEdit), absolute.
    pub files: Vec<PathBuf>,
    /// Folders its commands went into, where that can be told.
    pub dirs: Vec<PathBuf>,
    /// It ran shell commands: they may have changed anything.
    pub commands: bool,
}

/// What these entries' tool calls touched, absolute (relative paths are
/// taken from `folder`).
pub fn touched_in(entries: &[Entry], folder: &Path) -> Touched {
    let mut found = Touched::default();
    walk(entries, folder, &mut found);
    found
}

fn walk(entries: &[Entry], folder: &Path, found: &mut Touched) {
    for e in entries {
        let Entry::Tool(t) = e else { continue };
        if let Some(run) = &t.run {
            walk(&run.steps, folder, found);
        }
        // (A command that failed may still have changed things.)
        if t.name == "Bash" {
            found.commands = true;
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

/// A Bash call's command, from its detail (where its description follows
/// after a blank line, as a comment).
pub fn command_of(detail: &str) -> &str {
    match detail.rfind("\n\n# ") {
        Some(at) => &detail[..at],
        None => detail,
    }
}

/// `~`, `$HOME` and relative paths made absolute.
pub fn absolute(path: &str, folder: &Path) -> PathBuf {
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

/// When an entry happened (Unix seconds), when it says (0: not known).
pub fn entry_at(e: &Entry) -> u64 {
    match e {
        Entry::User { at, .. } | Entry::Assistant { at, .. } | Entry::Notice { at, .. } => *at,
        Entry::Note(n) => n.at,
        Entry::Tool(t) => t.at,
        Entry::Thinking { .. } | Entry::Permission(_) => 0,
    }
}

//! The review's list of changes as rows: each repository (or folder of
//! files outside Git) a node of its own, closed or open; under it, each
//! layer's heading (not staged, as they are now, staged, each commit) and
//! its files, flat or by folder (`[git] tree`). What is closed is kept by
//! key (`repo_key`, `folder_key`): the same repository or folder stays
//! closed as the review is read again, and with the tab.

use shed_git::LineKind;
use shed_git::layout::{FolderRow, folder_rows};

use crate::{Change, Found, Layer};

/// A layer's heading under a repository (commits have their own row).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    /// Not staged.
    Unstaged,
    /// Files outside Git, as they are now.
    File,
    Staged,
}

/// A row of the review's list.
#[derive(Clone, Debug, PartialEq)]
pub enum Row {
    /// A repository (or a folder of files outside Git): its node.
    Repo { repo: usize, open: bool },
    /// A layer's heading, with how many changes are in it.
    Section { repo: usize, section: Section, count: usize },
    /// A commit's heading (its place in `RepoReview::commits`).
    Commit { repo: usize, commit: usize },
    /// What can be done with a commit (undo, amend, revert), under its heading.
    CommitActions { repo: usize, commit: usize },
    /// A folder of a layer's files (`[git] tree`): its key (`folder_key`),
    /// the changes under it (by their place in `Found::changes`).
    Folder { repo: usize, key: String, name: String, depth: usize, changes: Vec<usize>, open: bool },
    /// A change, by its place in `Found::changes`; its depth in the tree
    /// (`None`: listed flat).
    File { change: usize, depth: Option<usize> },
    /// Git's record does not go back to the start of the review: commits are not shown.
    NoBase { repo: usize },
}

impl Row {
    /// Rows the keyboard lands on: repositories, folders and files.
    pub fn is_stop(&self) -> bool {
        matches!(self, Row::Repo { .. } | Row::Folder { .. } | Row::File { .. })
    }
}

/// A repository's numbers, for its row.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    /// Its changes (a file in two layers counts twice).
    pub changes: usize,
    /// Lines added and removed, over its changes.
    pub added: usize,
    pub removed: usize,
    /// Its changes marked viewed.
    pub viewed: usize,
}

/// How a layer is named in keys (as in `Change::key`).
pub(crate) fn layer_key(layer: &Layer) -> String {
    match layer {
        Layer::Unstaged { .. } => "worktree".to_string(),
        Layer::Staged => "index".to_string(),
        Layer::Committed { hash, .. } => format!("commit {hash}"),
        Layer::File => "file".to_string(),
    }
}

impl Found {
    /// What a repository's node is kept closed under: its root.
    pub fn repo_key(&self, repo: usize) -> String {
        self.repos[repo].repo.root.display().to_string()
    }

    /// What a folder of a layer's files is kept closed under: the
    /// repository's root, the layer (as in `Change::key`) and the folder.
    pub fn folder_key(&self, repo: usize, layer: &str, folder: &str) -> String {
        format!("{}|{layer}|{folder}/", self.repos[repo].repo.root.display())
    }

    /// A repository's numbers; `viewed` says whether a change (by its
    /// place in `changes`) is marked viewed.
    pub fn counts(&self, repo: usize, viewed: impl Fn(usize) -> bool) -> Counts {
        let mut n = Counts::default();
        for (i, c) in self.changes.iter().enumerate().filter(|(_, c)| c.repo == repo) {
            n.changes += 1;
            if viewed(i) {
                n.viewed += 1;
            }
            // A file outside Git has nothing it is compared with.
            if c.layer != Layer::File {
                for line in c.hunks.iter().flat_map(|h| &h.lines) {
                    match line.kind {
                        LineKind::Added => n.added += 1,
                        LineKind::Removed => n.removed += 1,
                        LineKind::Context => {}
                    }
                }
            }
        }
        n
    }

    /// Whether a repository has anything to show: changes or commits.
    fn shows(&self, repo: usize) -> bool {
        !self.repos[repo].commits.is_empty() || self.changes.iter().any(|c| c.repo == repo)
    }

    /// The list's rows. `closed` says whether a key (`repo_key`,
    /// `folder_key`) is closed; `tree` lists files by folder; `actions`
    /// puts a row of actions under each commit that has some; `no_base`
    /// notes, under a repository Git's record does not go back far enough
    /// in, that its commits are not shown.
    pub fn rows(&self, tree: bool, closed: &dyn Fn(&str) -> bool, actions: bool, no_base: bool) -> Vec<Row> {
        let mut rows = Vec::new();
        for (ri, repo) in self.repos.iter().enumerate() {
            if !self.shows(ri) {
                continue;
            }
            let open = !closed(&self.repo_key(ri));
            rows.push(Row::Repo { repo: ri, open });
            if !open {
                continue;
            }
            let mine = |pick: &dyn Fn(&Layer) -> bool| self.changes.iter().enumerate().filter(|(_, c)| c.repo == ri && pick(&c.layer)).collect::<Vec<_>>();
            let files = |rows: &mut Vec<Row>, layer: &str, items: Vec<(usize, &Change)>| {
                if !tree {
                    rows.extend(items.into_iter().map(|(i, _)| Row::File { change: i, depth: None }));
                    return;
                }
                let paths: Vec<&str> = items.iter().map(|(_, c)| c.path.as_str()).collect();
                for fr in folder_rows(&paths, |dir| closed(&self.folder_key(ri, layer, dir))) {
                    rows.push(match fr {
                        FolderRow::File { index, depth } => Row::File { change: items[index].0, depth: Some(depth) },
                        FolderRow::Folder { path, name, depth, files, open } => {
                            Row::Folder { repo: ri, key: self.folder_key(ri, layer, &path), name, depth, changes: files.into_iter().map(|f| items[f].0).collect(), open }
                        }
                    });
                }
            };
            for (section, pick) in [
                (Section::Unstaged, &(|l: &Layer| matches!(l, Layer::Unstaged { .. })) as &dyn Fn(&Layer) -> bool),
                (Section::File, &|l: &Layer| *l == Layer::File),
                (Section::Staged, &|l: &Layer| *l == Layer::Staged),
            ] {
                let items = mine(pick);
                if items.is_empty() {
                    continue;
                }
                rows.push(Row::Section { repo: ri, section, count: items.len() });
                let layer = match section {
                    Section::Unstaged => "worktree",
                    Section::File => "file",
                    Section::Staged => "index",
                };
                files(&mut rows, layer, items);
            }
            for (ci, commit) in repo.commits.iter().enumerate() {
                rows.push(Row::Commit { repo: ri, commit: ci });
                if actions && (commit.pushed || repo.undoable(ci)) {
                    rows.push(Row::CommitActions { repo: ri, commit: ci });
                }
                let items = mine(&|l| matches!(l, Layer::Committed { hash, .. } if *hash == commit.hash));
                files(&mut rows, &format!("commit {}", commit.hash), items);
            }
            if no_base && repo.git && repo.base.is_none() {
                rows.push(Row::NoBase { repo: ri });
            }
        }
        rows
    }
}

impl crate::RepoReview {
    /// Whether a commit can go back to staged (or be amended): not pushed,
    /// and nothing pushed after it.
    pub fn undoable(&self, commit: usize) -> bool {
        !self.commits[commit].pushed && self.commits[..commit].iter().all(|c| !c.pushed)
    }
}

/// Where a change hidden by a closed repository or folder shows: the row
/// that hides it (the repository's, or the outermost closed folder's
/// shown), by its place in `rows`. `None` when the change has a row of its own.
pub fn hidden_under(found: &Found, rows: &[Row], change: usize) -> Option<usize> {
    let c = found.changes.get(change)?;
    if rows.iter().any(|r| matches!(r, Row::File { change: x, .. } if *x == change)) {
        return None;
    }
    let mut at = None;
    for (n, row) in rows.iter().enumerate() {
        match row {
            Row::Repo { repo, .. } if *repo == c.repo => at = Some(n),
            Row::Folder { changes, open: false, .. } if changes.contains(&change) => return Some(n),
            _ => {}
        }
    }
    at
}

/// Keeps a key closed, or open; at most `most` kept (the oldest go first).
pub fn set_closed(closed: &mut Vec<String>, key: &str, close: bool, most: usize) {
    closed.retain(|k| k != key);
    if close {
        closed.push(key.to_string());
    }
    if closed.len() > most {
        let n = closed.len() - most;
        closed.drain(..n);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CommitInfo, RepoReview};
    use shed_git::{Hunk, Line, Repo};
    use std::path::PathBuf;

    fn repo(root: &str, outside: bool, git: bool) -> RepoReview {
        let name = root.rsplit('/').next().unwrap().to_string();
        RepoReview { repo: Repo { root: PathBuf::from(root) }, name, outside, git, base: Some("b".into()), commits: Vec::new() }
    }

    fn change(repo: usize, layer: Layer, path: &str, added: usize, removed: usize) -> Change {
        let line = |kind| Line { kind, old: None, new: None, text: String::new(), no_newline: false };
        let lines: Vec<Line> = std::iter::repeat_n(LineKind::Added, added).chain(std::iter::repeat_n(LineKind::Removed, removed)).chain([LineKind::Context]).map(line).collect();
        let hunks = vec![Hunk { old_start: 1, old_len: 1, new_start: 1, new_len: 1, lines }];
        Change { repo, layer, path: path.into(), code: 'M', hunks, hash: "h".into(), pictures: None }
    }

    /// Two repositories (one with a commit), one outside the tab's
    /// folders, and a folder of files outside Git.
    fn found() -> Found {
        let mut app = repo("/w/app", false, true);
        app.commits.push(CommitInfo { hash: "c1".into(), short: "c1".into(), subject: "one".into(), pushed: false });
        Found {
            repos: vec![app, repo("/w/lib", false, true), repo("/x/site", true, true), repo("/tmp/notes", true, false), repo("/w/empty", false, true)],
            changes: vec![
                change(0, Layer::Unstaged { untracked: false }, "src/a.rs", 3, 1),
                change(0, Layer::Unstaged { untracked: false }, "src/b.rs", 1, 0),
                change(0, Layer::Committed { hash: "c1".into(), pushed: false }, "README.md", 2, 2),
                change(1, Layer::Staged, "lib.rs", 1, 1),
                change(2, Layer::Unstaged { untracked: true }, "news.md", 4, 0),
                change(3, Layer::File, "todo.txt", 0, 0),
            ],
            cut: false,
        }
    }

    fn shown(found: &Found, rows: &[Row]) -> Vec<String> {
        rows.iter()
            .map(|r| match r {
                Row::Repo { repo, open } => format!("{} {}", if *open { "v" } else { ">" }, found.repos[*repo].name),
                Row::Section { section, count, .. } => format!("  {section:?} ({count})"),
                Row::Commit { commit, repo } => format!("  commit {}", found.repos[*repo].commits[*commit].short),
                Row::CommitActions { .. } => "  (actions)".into(),
                Row::Folder { name, open, depth, .. } => format!("{}{} {name}/", "  ".repeat(depth + 1), if *open { "v" } else { ">" }),
                Row::File { change, depth } => format!("{}{}", "  ".repeat(depth.map_or(1, |d| d + 1)), found.changes[*change].path),
                Row::NoBase { .. } => "  (no base)".into(),
            })
            .collect()
    }

    #[test]
    fn each_repository_is_a_node_and_closing_one_hides_its_files() {
        let found = found();
        let open = found.rows(false, &|_| false, true, true);
        assert_eq!(
            shown(&found, &open),
            [
                "v app", "  Unstaged (2)", "  src/a.rs", "  src/b.rs", "  commit c1", "  (actions)", "  README.md",
                "v lib", "  Staged (1)", "  lib.rs",
                "v site", "  Unstaged (1)", "  news.md",
                "v notes", "  File (1)", "  todo.txt",
            ],
            "a repository with nothing to show is left out"
        );
        let key = found.repo_key(0);
        let closed = found.rows(false, &|k| k == key, true, true);
        assert_eq!(&shown(&found, &closed)[..3], ["> app", "v lib", "  Staged (1)"]);
        // Its files hide under its row.
        assert_eq!(hidden_under(&found, &closed, 1), Some(0));
        assert_eq!(hidden_under(&found, &closed, 3), None);
    }

    #[test]
    fn by_folder_folders_close_too() {
        let found = found();
        let key = found.folder_key(0, "worktree", "src");
        assert_eq!(key, "/w/app|worktree|src/");
        let rows = found.rows(true, &|k| k == key, false, false);
        assert_eq!(&shown(&found, &rows)[..4], ["v app", "  Unstaged (2)", "  > src/", "  commit c1"]);
        assert!(matches!(&rows[2], Row::Folder { changes, .. } if *changes == [0, 1]));
        assert_eq!(hidden_under(&found, &rows, 0), Some(2), "under the closed folder");
        // Closing the repository too: under it.
        let repo = found.repo_key(0);
        let rows = found.rows(true, &|k| k == key || k == repo, false, false);
        assert_eq!(hidden_under(&found, &rows, 0), Some(0));
    }

    #[test]
    fn a_repositorys_counts() {
        let found = found();
        assert_eq!(found.counts(0, |i| i == 1), Counts { changes: 3, added: 6, removed: 3, viewed: 1 });
        // Files outside Git have nothing to compare: no lines counted.
        assert_eq!(found.counts(3, |_| false), Counts { changes: 1, added: 0, removed: 0, viewed: 0 });
    }

    #[test]
    fn closed_keys_are_kept_within_bounds() {
        let mut closed = Vec::new();
        set_closed(&mut closed, "a", true, 2);
        set_closed(&mut closed, "b", true, 2);
        set_closed(&mut closed, "a", true, 2);
        assert_eq!(closed, ["b", "a"]);
        set_closed(&mut closed, "c", true, 2);
        assert_eq!(closed, ["a", "c"]);
        set_closed(&mut closed, "a", false, 2);
        assert_eq!(closed, ["c"]);
    }
}

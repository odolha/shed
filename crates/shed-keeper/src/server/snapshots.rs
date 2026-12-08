//! Snapshots of the repositories as an AI tab's turn begins
//! (`AiTab::snapshots`), which the review compares with (`shed-review`):
//! each repository's commit and a tree of its whole working folder, made
//! with a temporary index (`shed_git::snapshot`), so nothing the user's
//! Git keeps changes. Taken off the keeper's lock, within `SNAPSHOT_TIME`
//! for all of them; the message goes out meanwhile (Claude takes seconds
//! to change anything), the snapshot noted as pending until done.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use shed_ai::touched::Touched;
use shed_git::Repo;
use shed_git::snapshot::Limits;
use shed_model::{RepoSnapshot, TabId, TabKind, TurnSnapshot};
use tracing::{debug, warn};

use super::{Keeper, State};

/// How long a turn's snapshots may take, all repositories together;
/// past it, those not taken are not there (the review shows less for them).
const SNAPSHOT_TIME: Duration = Duration::from_secs(5);

/// The folder `path` is, or the nearest one there still is above it.
fn existing_dir(path: &Path) -> Option<&Path> {
    let mut dir = Some(path);
    while let Some(d) = dir {
        if d.is_dir() {
            return Some(d);
        }
        dir = d.parent();
    }
    None
}

/// Snapshots of the repositories `dirs` are in, each once, until `deadline`.
pub(super) fn take_snapshots(dirs: &[PathBuf], deadline: Instant) -> Vec<RepoSnapshot> {
    let mut repos: Vec<Repo> = Vec::new();
    let mut asked: Vec<&Path> = Vec::new();
    for dir in dirs {
        let Some(dir) = existing_dir(dir) else { continue };
        if asked.contains(&dir) || Instant::now() >= deadline {
            continue;
        }
        asked.push(dir);
        if let Some(repo) = Repo::find(dir)
            && !repos.iter().any(|r| r.root == repo.root)
        {
            repos.push(repo);
        }
    }
    let limits = Limits { deadline, ..Limits::within(SNAPSHOT_TIME) };
    repos
        .into_iter()
        .filter_map(|repo| match repo.snapshot(&limits) {
            Ok(s) => Some(RepoSnapshot { root: repo.root, head: s.head, tree: s.tree }),
            Err(e) => {
                warn!(root = %repo.root.display(), "no snapshot for the review: {e}");
                None
            }
        })
        .collect()
}

impl Keeper {
    /// Takes the snapshot of a turn that begins now (`turn`, its
    /// repositories still to fill in): the tab's folders' repositories,
    /// and those the session touched so far (`touched`: files edited,
    /// folders gone into). Noted on the tab as pending at once; filled in
    /// off the lock, and saved with the bench.
    pub(super) fn ai_snapshot(self: &Arc<Self>, st: &mut State, tab: TabId, turn: TurnSnapshot, touched: Touched) {
        let Some(TabKind::Ai(ai)) = st.tree.tab_mut(tab).map(|t| &mut t.kind) else { return };
        let mut dirs: Vec<PathBuf> = vec![ai.folder.clone()];
        dirs.extend(ai.add_dirs.iter().cloned());
        dirs.extend(touched.files.iter().filter_map(|f| f.parent().map(Path::to_path_buf)));
        dirs.extend(touched.dirs);
        let mut seen = std::collections::HashSet::new();
        dirs.retain(|d| seen.insert(d.clone()));
        let key = (turn.at, turn.uuid.clone(), turn.session.clone());
        ai.keep_snapshot(TurnSnapshot { pending: true, repos: Vec::new(), ..turn });
        st.broadcast_tree();
        let keeper = self.clone();
        tokio::task::spawn_blocking(move || {
            let started = Instant::now();
            let repos = take_snapshots(&dirs, started + SNAPSHOT_TIME);
            debug!(%tab, repos = repos.len(), ms = started.elapsed().as_millis() as u64, "turn snapshot taken");
            let mut st = keeper.lock();
            let Some(TabKind::Ai(ai)) = st.tree.tab_mut(tab).map(|t| &mut t.kind) else { return };
            let Some(s) = ai.snapshots.iter_mut().find(|s| s.pending && s.at == key.0 && s.uuid == key.1 && s.session == key.2) else { return };
            s.repos = repos;
            s.pending = false;
            st.broadcast_tree();
            drop(st);
            keeper.save_soon.notify_one();
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn git(dir: &Path, args: &[&str]) {
        let ok = std::process::Command::new("git").arg("-C").arg(dir).args(args).output().unwrap();
        assert!(ok.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&ok.stderr));
    }

    #[test]
    fn each_repository_once_and_none_outside_git() {
        let dir = tempfile::tempdir().unwrap();
        let work = dir.path().join("work");
        std::fs::create_dir_all(work.join("src")).unwrap();
        git(&work, &["init", "-q", "-b", "main"]);
        std::fs::write(work.join("src/a.rs"), "a\n").unwrap();
        let plain = dir.path().join("plain");
        std::fs::create_dir_all(&plain).unwrap();
        let dirs = vec![work.clone(), work.join("src"), work.join("src/gone/deeper"), plain];
        let snaps = take_snapshots(&dirs, Instant::now() + Duration::from_secs(20));
        assert_eq!(snaps.len(), 1);
        assert_eq!(snaps[0].root, work.canonicalize().unwrap());
        assert_eq!(snaps[0].head, "", "no commit yet");
        assert!(!snaps[0].tree.is_empty());
        // Out of time: none.
        assert!(take_snapshots(&dirs, Instant::now()).is_empty());
    }
}

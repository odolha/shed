//! A repository's whole working folder as a Git tree, taken without
//! touching what Git keeps for the user: the index used is a temporary
//! copy (`GIT_INDEX_FILE`), no ref or config changes, and the objects
//! written are ones nothing refers to (`git gc` drops them after its grace
//! period, two weeks by default). Untracked files not ignored are in it;
//! very large ones, and folders of too many new files, make it give up or
//! leave them out, so the user's object store does not fill up.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use crate::{GitError, Repo, Result};

/// A working folder as it was: HEAD's commit (empty before the first) and
/// a tree of every file, tracked or untracked and not ignored.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snapshot {
    pub head: String,
    pub tree: String,
}

/// How far a snapshot may go.
#[derive(Clone, Debug)]
pub struct Limits {
    /// An untracked file larger than this is left out (bytes).
    pub max_file: u64,
    /// More untracked files than this (not ignored), or more bytes of them,
    /// and no snapshot is taken: they would all go into the object store.
    pub max_untracked: usize,
    pub max_untracked_bytes: u64,
    /// Given up (and every `git` it runs stopped) past this.
    pub deadline: Instant,
}

impl Limits {
    /// The usual limits, with `time` to take it in.
    pub fn within(time: Duration) -> Self {
        Self { max_file: 50 * 1024 * 1024, max_untracked: 10_000, max_untracked_bytes: 500 * 1024 * 1024, deadline: Instant::now() + time }
    }
}

/// A file that differs between two trees.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TreeChange {
    /// `A`, `M`, `D`, `R` (renamed), `T` (its kind changed).
    pub code: char,
    pub path: String,
    /// Where a renamed file was.
    pub old_path: Option<String>,
}

/// The temporary index is written whole, never split: a split index would
/// put a shared part of it in the repository's own folder.
const NO_SPLIT: [&str; 2] = ["-c", "core.splitIndex=false"];

/// The git command `args` run, past the options before it.
fn command_name<'a>(args: &[&'a str]) -> &'a str {
    args.iter().copied().find(|a| !a.starts_with('-') && !a.contains('=')).unwrap_or_default()
}

impl Repo {
    /// Runs git with `args` (and `env`), stopped at `deadline`; its output,
    /// or what it said on failure.
    fn run_until(&self, args: &[&str], env: &[(&str, &Path)], input: Option<Vec<u8>>, deadline: Instant) -> Result<Vec<u8>> {
        if Instant::now() >= deadline {
            return Err(GitError(format!("no time left for git {}", command_name(args))));
        }
        let mut cmd = self.git();
        cmd.args(args).stdout(Stdio::piped()).stderr(Stdio::piped());
        for (k, v) in env {
            cmd.env(k, v);
        }
        if input.is_some() {
            cmd.stdin(Stdio::piped());
        }
        let mut child = cmd.spawn().map_err(|e| GitError(format!("cannot run git: {e}")))?;
        let writer = match (input, child.stdin.take()) {
            (Some(bytes), Some(mut stdin)) => Some(std::thread::spawn(move || {
                let _ = stdin.write_all(&bytes);
            })),
            _ => None,
        };
        let (mut out, mut err) = (child.stdout.take().unwrap(), child.stderr.take().unwrap());
        let reader = std::thread::spawn(move || {
            let mut b = Vec::new();
            let _ = out.read_to_end(&mut b);
            b
        });
        let err_reader = std::thread::spawn(move || {
            let mut b = Vec::new();
            let _ = err.read_to_end(&mut b);
            b
        });
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break Ok(status),
                Ok(None) if Instant::now() >= deadline => {
                    let _ = child.kill();
                    let _ = child.wait();
                    break Err(GitError(format!("git {} took too long", command_name(args))));
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(5)),
                Err(e) => break Err(GitError(e.to_string())),
            }
        };
        let out = reader.join().unwrap_or_default();
        let err = err_reader.join().unwrap_or_default();
        if let Some(w) = writer {
            let _ = w.join();
        }
        let status = status?;
        if status.success() {
            Ok(out)
        } else {
            let err = String::from_utf8_lossy(&err).trim().to_string();
            Err(GitError(if err.is_empty() { format!("git {} failed", command_name(args)) } else { err }))
        }
    }

    /// The working folder as it is now, as a tree (see the module's notes):
    /// nothing the user's Git keeps changes but new objects nothing refers to.
    pub fn snapshot(&self, limits: &Limits) -> Result<Snapshot> {
        let deadline = limits.deadline;
        let text = |b: Vec<u8>| String::from_utf8_lossy(&b).trim().to_string();
        // (No commit yet: an empty head.)
        let head = self.run_until(&["rev-parse", "--verify", "-q", "HEAD"], &[], None, deadline).map(text).unwrap_or_default();
        let index = self.run_until(&["rev-parse", "--git-path", "index"], &[], None, deadline).map(text)?;
        let index = self.root.join(index);
        let tmp = tempfile::Builder::new().prefix("shed-snapshot-").tempdir().map_err(|e| GitError(format!("no temporary folder: {e}")))?;
        let tmp_index: PathBuf = tmp.path().join("index");
        let env = [("GIT_INDEX_FILE", tmp_index.as_path())];
        // A copy of the user's index (what it knows of each file saves reading
        // them again); without one, HEAD's files.
        if std::fs::copy(&index, &tmp_index).is_err() && !head.is_empty() {
            self.run_until(&[NO_SPLIT[0], NO_SPLIT[1], "read-tree", "HEAD"], &env, None, deadline)?;
        }
        // Tracked files as they are (changed, deleted; a conflict as it is now).
        self.run_until(&[NO_SPLIT[0], NO_SPLIT[1], "add", "-u"], &env, None, deadline)?;
        // Untracked files not ignored, unless too many or too big.
        let mut tries = 0;
        loop {
            let listed = self.run_until(&["ls-files", "--others", "--exclude-standard", "-z"], &env, None, deadline)?;
            let listed = String::from_utf8_lossy(&listed).into_owned();
            // (A repository inside this one, `dir/`, is its own.)
            let files: Vec<&str> = listed.split('\0').filter(|f| !f.is_empty() && !f.ends_with('/')).collect();
            if files.len() > limits.max_untracked {
                return Err(GitError(format!("{} untracked files: too many to keep a copy of", files.len())));
            }
            let mut total = 0u64;
            let mut take = Vec::new();
            for f in files {
                let size = std::fs::symlink_metadata(self.root.join(f)).map(|m| m.len()).unwrap_or(0);
                if size > limits.max_file {
                    continue;
                }
                total += size;
                take.push(f);
            }
            if total > limits.max_untracked_bytes {
                return Err(GitError(format!("{} MB of untracked files: too much to keep a copy of", total / (1024 * 1024))));
            }
            if take.is_empty() {
                break;
            }
            let mut input = Vec::new();
            for f in take {
                input.extend_from_slice(f.as_bytes());
                input.push(0);
            }
            let literal = [("GIT_INDEX_FILE", tmp_index.as_path()), ("GIT_LITERAL_PATHSPECS", Path::new("1"))];
            match self.run_until(&[NO_SPLIT[0], NO_SPLIT[1], "add", "--pathspec-from-file=-", "--pathspec-file-nul"], &literal, Some(input), deadline) {
                Ok(_) => break,
                // A file went meanwhile: listed again, once.
                Err(_) if tries == 0 && Instant::now() < deadline => tries += 1,
                Err(e) => return Err(e),
            }
        }
        let tree = self.run_until(&[NO_SPLIT[0], NO_SPLIT[1], "write-tree"], &env, None, deadline).map(text)?;
        if tree.is_empty() {
            return Err(GitError("git write-tree said nothing".into()));
        }
        Ok(Snapshot { head, tree })
    }

    /// Whether the repository still has this object (`git gc` may have
    /// dropped a snapshot's).
    pub fn has_object(&self, hash: &str) -> bool {
        !hash.is_empty() && self.git().args(["cat-file", "-e", hash]).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success())
    }

    /// The files that differ between two trees (or commits), renames found.
    pub fn tree_diff(&self, from: &str, to: &str) -> Result<Vec<TreeChange>> {
        let out = self.run(&["diff-tree", "-r", "-M", "--no-commit-id", "--name-status", "-z", from, to])?;
        let parts: Vec<&str> = out.split('\0').filter(|p| !p.is_empty()).collect();
        let mut changes = Vec::new();
        let mut i = 0;
        while i < parts.len() {
            let code = parts[i].chars().next().unwrap_or('M');
            if matches!(code, 'R' | 'C') {
                if let (Some(old), Some(new)) = (parts.get(i + 1), parts.get(i + 2)) {
                    // A copy leaves the old one where it was: a new file.
                    let (code, old_path) = if code == 'R' { ('R', Some(old.to_string())) } else { ('A', None) };
                    changes.push(TreeChange { code, path: new.to_string(), old_path });
                }
                i += 3;
            } else {
                if let Some(path) = parts.get(i + 1) {
                    changes.push(TreeChange { code, path: path.to_string(), old_path: None });
                }
                i += 2;
            }
        }
        Ok(changes)
    }

    /// Several files' bytes at once (`rev:path` each, as `git show` takes
    /// them); empty for one that is not there.
    pub fn blobs(&self, specs: &[String]) -> Vec<Vec<u8>> {
        let mut found = vec![Vec::new(); specs.len()];
        // (A path with a line break in it cannot be asked this way.)
        let asked: Vec<usize> = (0..specs.len()).filter(|&i| !specs[i].contains('\n')).collect();
        if asked.is_empty() {
            return found;
        }
        let mut input = Vec::new();
        for &i in &asked {
            input.extend_from_slice(specs[i].as_bytes());
            input.push(b'\n');
        }
        let Ok(out) = self.run_until(&["cat-file", "--batch"], &[], Some(input), Instant::now() + Duration::from_secs(60)) else { return found };
        let mut at = 0;
        for &i in &asked {
            let Some(end) = out[at..].iter().position(|&b| b == b'\n').map(|n| at + n) else { break };
            let header = String::from_utf8_lossy(&out[at..end]).into_owned();
            at = end + 1;
            let mut words = header.rsplitn(3, ' ');
            let (Some(size), Some(kind)) = (words.next(), words.next()) else { continue };
            let Ok(size) = size.parse::<usize>() else { continue };
            if at + size > out.len() {
                break;
            }
            if kind == "blob" {
                found[i] = out[at..at + size].to_vec();
            }
            // The object, then a line break.
            at += size + 1;
        }
        found
    }

    /// The files each commit in `range` (`base..HEAD`) changed, newest first.
    pub fn commit_paths(&self, range: &str) -> Result<Vec<(String, Vec<String>)>> {
        let out = self.run(&["log", "--format=%x01%H", "--name-only", "-z", "-M", range])?;
        Ok(out
            .split('\x01')
            .filter(|r| !r.is_empty())
            .filter_map(|r| {
                let (hash, rest) = r.split_once('\0').unwrap_or((r, ""));
                let hash = hash.trim();
                (!hash.is_empty()).then(|| (hash.to_string(), rest.split('\0').map(|p| p.trim_start_matches('\n')).filter(|p| !p.is_empty()).map(String::from).collect()))
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo() -> (tempfile::TempDir, Repo) {
        let dir = tempfile::tempdir().unwrap();
        let r = Repo { root: dir.path().to_path_buf() };
        r.run(&["init", "-q", "-b", "main"]).unwrap();
        for (k, v) in [("user.email", "t@example.com"), ("user.name", "T"), ("commit.gpgsign", "false")] {
            r.run(&["config", k, v]).unwrap();
        }
        (dir, r)
    }

    fn write(r: &Repo, path: &str, text: &str) {
        let full = r.root.join(path);
        std::fs::create_dir_all(full.parent().unwrap()).unwrap();
        std::fs::write(full, text).unwrap();
    }

    /// What the user's Git keeps: the index's bytes, status, refs, config.
    fn kept(r: &Repo) -> (Vec<u8>, String, String, String) {
        (
            std::fs::read(r.root.join(".git/index")).unwrap_or_default(),
            r.run(&["status", "--porcelain=v2", "--branch", "--untracked-files=all"]).unwrap(),
            r.run(&["for-each-ref"]).unwrap() + &r.run(&["stash", "list"]).unwrap(),
            std::fs::read_to_string(r.root.join(".git/config")).unwrap(),
        )
    }

    fn limits() -> Limits {
        Limits::within(Duration::from_secs(20))
    }

    #[test]
    fn a_snapshot_leaves_the_users_git_alone_and_has_every_file_not_ignored() {
        let (_d, r) = repo();
        write(&r, ".gitignore", "*.log\n");
        write(&r, "a.txt", "a\n");
        write(&r, "gone.txt", "gone\n");
        r.stage(&[".gitignore".into(), "a.txt".into(), "gone.txt".into()]).unwrap();
        r.commit("first", false).unwrap();
        // Staged, not staged, deleted, untracked (in a new folder too), ignored.
        write(&r, "a.txt", "a, staged\n");
        r.stage(&["a.txt".into()]).unwrap();
        write(&r, "a.txt", "a, staged, then more\n");
        std::fs::remove_file(r.root.join("gone.txt")).unwrap();
        write(&r, "new.txt", "new\n");
        write(&r, "dir/deep/new.rs", "fn x() {}\n");
        write(&r, "debug.log", "noise\n");
        let before = kept(&r);
        let snap = r.snapshot(&limits()).unwrap();
        assert_eq!(kept(&r), before, "index, status, refs and config as they were");
        assert_eq!(snap.head, r.run(&["rev-parse", "HEAD"]).unwrap().trim());
        let files = r.run(&["ls-tree", "-r", "--name-only", &snap.tree]).unwrap();
        let files: Vec<&str> = files.lines().collect();
        assert_eq!(files, [".gitignore", "a.txt", "dir/deep/new.rs", "new.txt"]);
        assert_eq!(r.show(&snap.tree, "a.txt"), "a, staged, then more\n");
        assert!(r.has_object(&snap.tree));
        assert!(!r.has_object("0123456789012345678901234567890123456789"));
        // The same folder again: the same tree.
        assert_eq!(r.snapshot(&limits()).unwrap().tree, snap.tree);

        // What changed since, renames found.
        std::fs::rename(r.root.join("dir/deep/new.rs"), r.root.join("dir/moved.rs")).unwrap();
        write(&r, "new.txt", "new, changed\n");
        let now = r.snapshot(&limits()).unwrap();
        let changes = r.tree_diff(&snap.tree, &now.tree).unwrap();
        assert_eq!(
            changes,
            [
                TreeChange { code: 'R', path: "dir/moved.rs".into(), old_path: Some("dir/deep/new.rs".into()) },
                TreeChange { code: 'M', path: "new.txt".into(), old_path: None },
            ]
        );
        let blobs = r.blobs(&[format!("{}:new.txt", snap.tree), format!("{}:new.txt", now.tree), format!("{}:nothing", now.tree)]);
        assert_eq!(blobs, [b"new\n".to_vec(), b"new, changed\n".to_vec(), Vec::new()]);
        assert_eq!(kept(&r).0, before.0, "the index still as it was");
    }

    #[test]
    fn big_untracked_files_are_left_out_and_too_many_give_up() {
        let (_d, r) = repo();
        write(&r, "small.txt", "small\n");
        write(&r, "big.bin", &"x".repeat(5000));
        // No commit yet: an empty head, every file untracked.
        let snap = r.snapshot(&Limits { max_file: 1000, ..limits() }).unwrap();
        assert_eq!(snap.head, "");
        assert_eq!(r.run(&["ls-tree", "-r", "--name-only", &snap.tree]).unwrap().trim(), "small.txt");
        assert!(!r.root.join(".git/index").exists(), "no index made for the user");
        // Too many, or too much: none taken.
        assert!(r.snapshot(&Limits { max_untracked: 1, ..limits() }).is_err());
        assert!(r.snapshot(&Limits { max_untracked_bytes: 10, ..limits() }).is_err());
        // Out of time: given up.
        assert!(r.snapshot(&Limits { deadline: Instant::now(), ..limits() }).is_err());
    }

    #[test]
    fn the_files_of_each_commit() {
        let (_d, r) = repo();
        write(&r, "a", "a\n");
        r.stage(&["a".into()]).unwrap();
        r.commit("one", false).unwrap();
        let base = r.run(&["rev-parse", "HEAD"]).unwrap().trim().to_string();
        write(&r, "b c", "b\n");
        write(&r, "a", "a2\n");
        r.stage(&["b c".into(), "a".into()]).unwrap();
        r.commit("two", false).unwrap();
        write(&r, "a", "a3\n");
        r.stage(&["a".into()]).unwrap();
        r.commit("three", false).unwrap();
        let commits = r.commit_paths(&format!("{base}..HEAD")).unwrap();
        let files: Vec<Vec<String>> = commits.iter().map(|(_, f)| f.clone()).collect();
        assert_eq!(files, [vec!["a".to_string()], vec!["a".to_string(), "b c".to_string()]]);
        assert_eq!(commits[0].0, r.run(&["rev-parse", "HEAD"]).unwrap().trim());
    }
}

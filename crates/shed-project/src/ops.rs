//! Changing a project's files: renaming and moving, copying, deleting to the
//! trash, and the names copies get. Plain filesystem operations (Git sees a
//! move as a file deleted and another added until it is staged); nothing is
//! ever written over: an entry already at the destination is refused.

use std::io;
use std::path::{Path, PathBuf};

/// Where deleted entries go.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Trash {
    /// The system's: the freedesktop trash on Linux (the home one, or the
    /// volume's `.Trash-<uid>`), the Finder's on macOS. Restored from there
    /// as any deleted file is.
    #[default]
    System,
    /// A folder of one's own, each entry put in it as `<unix seconds>-<name>`
    /// (for tests, which must never touch the real trash).
    Folder(PathBuf),
}

/// Whether `name` can name an entry in a folder: not empty, no slashes, not
/// `.` or `..`.
pub fn check_name(name: &str) -> Result<(), String> {
    if name.trim().is_empty() {
        return Err("a name is needed".into());
    }
    if name.contains('/') || name.contains('\0') {
        return Err("a name cannot have slashes in it".into());
    }
    if name == "." || name == ".." {
        return Err(format!("“{name}” cannot name a file"));
    }
    Ok(())
}

/// How many characters of a file's name come before its extension (`main`
/// of `main.rs`): what renaming selects. A folder's name, a dotfile's
/// (`.gitignore`) or one without a dot is all name.
pub fn stem_chars(name: &str, dir: bool) -> usize {
    let all = name.chars().count();
    if dir {
        return all;
    }
    match name.rfind('.') {
        Some(0) | None => all,
        Some(at) => name[..at].chars().count(),
    }
}

/// The `n`th copy's name of `name`: `a copy.txt`, then `a copy 2.txt`; a
/// folder's (and an extensionless file's) `src copy`, `src copy 2`.
pub fn copy_name(name: &str, n: usize, dir: bool) -> String {
    let stem = stem_chars(name, dir);
    let at = name.char_indices().nth(stem).map_or(name.len(), |(i, _)| i);
    let (base, ext) = name.split_at(at);
    if n <= 1 { format!("{base} copy{ext}") } else { format!("{base} copy {n}{ext}") }
}

/// `name` if it is free (`taken` says which are not), else the first free
/// copy's name.
pub fn free_name(name: &str, dir: bool, taken: impl Fn(&str) -> bool) -> String {
    if !taken(name) {
        return name.to_string();
    }
    (1..).map(|n| copy_name(name, n, dir)).find(|c| !taken(c)).expect("a free name")
}

/// Whether something is at `path` (a dangling link counts).
fn is_there(path: &Path) -> bool {
    path.symlink_metadata().is_ok()
}

/// `a` and `b` are the same entry (a name differing only in case, on a
/// file system that ignores case).
fn same_entry(a: &Path, b: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    match (a.symlink_metadata(), b.symlink_metadata()) {
        (Ok(a), Ok(b)) => a.dev() == b.dev() && a.ino() == b.ino(),
        _ => false,
    }
}

/// Why `from` cannot go to `to`: into itself or a folder of its own, or
/// over something already there.
fn check_destination(from: &Path, to: &Path) -> io::Result<()> {
    if to != from && to.starts_with(from) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "a folder cannot go into itself"));
    }
    if is_there(to) && !same_entry(from, to) {
        return Err(io::Error::new(io::ErrorKind::AlreadyExists, format!("“{}” is there already", name_of(to))));
    }
    if !to.parent().is_some_and(Path::is_dir) {
        return Err(io::Error::new(io::ErrorKind::NotFound, "no such folder"));
    }
    Ok(())
}

fn name_of(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// Renames or moves `from` (a file, a folder, a link) to `to`. Across file
/// systems it is copied, then removed.
pub fn move_entry(from: &Path, to: &Path) -> io::Result<()> {
    if from == to {
        return Ok(());
    }
    if !is_there(from) {
        return Err(io::Error::new(io::ErrorKind::NotFound, format!("“{}” is not there", name_of(from))));
    }
    check_destination(from, to)?;
    match std::fs::rename(from, to) {
        Err(e) if e.kind() == io::ErrorKind::CrossesDevices => {
            copy_tree(from, to)?;
            if from.symlink_metadata()?.is_dir() { std::fs::remove_dir_all(from) } else { std::fs::remove_file(from) }
        }
        other => other,
    }
}

/// Copies `from` (a file, or a folder with everything in it) to `to`.
/// Links are copied as links, never followed.
pub fn copy_entry(from: &Path, to: &Path) -> io::Result<()> {
    if !is_there(from) {
        return Err(io::Error::new(io::ErrorKind::NotFound, format!("“{}” is not there", name_of(from))));
    }
    if from == to || is_there(to) {
        return Err(io::Error::new(io::ErrorKind::AlreadyExists, format!("“{}” is there already", name_of(to))));
    }
    check_destination(from, to)?;
    copy_tree(from, to)
}

fn copy_tree(from: &Path, to: &Path) -> io::Result<()> {
    let meta = from.symlink_metadata()?;
    if meta.file_type().is_symlink() {
        std::os::unix::fs::symlink(std::fs::read_link(from)?, to)
    } else if meta.is_dir() {
        std::fs::create_dir(to)?;
        for entry in std::fs::read_dir(from)? {
            let entry = entry?;
            copy_tree(&entry.path(), &to.join(entry.file_name()))?;
        }
        std::fs::set_permissions(to, meta.permissions())
    } else {
        std::fs::copy(from, to).map(drop)
    }
}

/// Moves `path` to the trash.
pub fn trash(path: &Path, to: &Trash) -> io::Result<()> {
    if !is_there(path) {
        return Err(io::Error::new(io::ErrorKind::NotFound, format!("“{}” is not there", name_of(path))));
    }
    match to {
        Trash::System => system_trash(path),
        Trash::Folder(dir) => {
            std::fs::create_dir_all(dir)?;
            let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
            let name = name_of(path);
            let at = (1..).map(|n| if n == 1 { dir.join(format!("{secs}-{name}")) } else { dir.join(format!("{secs}-{n}-{name}")) }).find(|p| !is_there(p)).expect("a free name");
            move_entry(path, &at)
        }
    }
}

fn system_trash(path: &Path) -> io::Result<()> {
    #[cfg(target_os = "macos")]
    let done = {
        // The file manager's call, not a script asking the Finder (which
        // needs the user to let Shed control it).
        use trash::macos::{DeleteMethod, TrashContextExtMacos};
        let mut ctx = trash::TrashContext::new();
        ctx.set_delete_method(DeleteMethod::NsFileManager);
        ctx.delete(path)
    };
    #[cfg(not(target_os = "macos"))]
    let done = trash::delete(path);
    done.map_err(|e| io::Error::other(e.to_string()))
}

/// Where `path` is once `from` went to `to`: itself, or what is inside
/// `from`; `None` if it is not under `from`.
pub fn moved(path: &Path, from: &Path, to: &Path) -> Option<PathBuf> {
    let rest = path.strip_prefix(from).ok()?;
    Some(if rest.as_os_str().is_empty() { to.to_path_buf() } else { to.join(rest) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_their_copies() {
        assert_eq!(stem_chars("main.rs", false), 4);
        assert_eq!(stem_chars("archive.tar.gz", false), 11);
        assert_eq!(stem_chars(".gitignore", false), 10);
        assert_eq!(stem_chars("Makefile", false), 8);
        assert_eq!(stem_chars("v1.2", true), 4);
        assert_eq!(stem_chars("é.txt", false), 1);
        assert_eq!(copy_name("a.txt", 1, false), "a copy.txt");
        assert_eq!(copy_name("a.txt", 2, false), "a copy 2.txt");
        assert_eq!(copy_name("src", 1, true), "src copy");
        assert_eq!(copy_name("my.folder", 3, true), "my.folder copy 3");
        assert_eq!(copy_name(".env", 1, false), ".env copy");
        let taken = ["a.txt", "a copy.txt"];
        assert_eq!(free_name("a.txt", false, |n| taken.contains(&n)), "a copy 2.txt");
        assert_eq!(free_name("b.txt", false, |n| taken.contains(&n)), "b.txt");
        assert!(check_name("ok.rs").is_ok());
        for bad in ["", "  ", "a/b", ".", ".."] {
            assert!(check_name(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn moving_and_copying_never_write_over() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        std::fs::create_dir_all(d.join("src/inner")).unwrap();
        std::fs::write(d.join("src/a.rs"), "a").unwrap();
        std::fs::write(d.join("src/inner/b.rs"), "b").unwrap();
        std::fs::write(d.join("top.txt"), "top").unwrap();
        std::os::unix::fs::symlink("/etc/hostname", d.join("src/link")).unwrap();
        // A folder copied whole; its link stays a link.
        copy_entry(&d.join("src"), &d.join("src copy")).unwrap();
        assert_eq!(std::fs::read_to_string(d.join("src copy/inner/b.rs")).unwrap(), "b");
        assert!(d.join("src copy/link").symlink_metadata().unwrap().file_type().is_symlink());
        // Never into itself, never over something.
        assert!(copy_entry(&d.join("src"), &d.join("src/inner/src")).is_err());
        assert!(move_entry(&d.join("src"), &d.join("src/inner/src")).is_err());
        assert_eq!(copy_entry(&d.join("top.txt"), &d.join("src/a.rs")).unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(move_entry(&d.join("top.txt"), &d.join("src/a.rs")).unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read_to_string(d.join("src/a.rs")).unwrap(), "a");
        // Nor into a folder that is not there.
        assert!(move_entry(&d.join("top.txt"), &d.join("nope/top.txt")).is_err());
        // Moved.
        move_entry(&d.join("top.txt"), &d.join("src/inner/top.txt")).unwrap();
        assert!(!d.join("top.txt").exists() && d.join("src/inner/top.txt").is_file());
        move_entry(&d.join("src/inner"), &d.join("inner")).unwrap();
        assert!(d.join("inner/b.rs").is_file());
        // Where things went.
        assert_eq!(moved(Path::new("/p/src/a/b.rs"), Path::new("/p/src"), Path::new("/p/lib")), Some(PathBuf::from("/p/lib/a/b.rs")));
        assert_eq!(moved(Path::new("/p/src"), Path::new("/p/src"), Path::new("/p/lib")), Some(PathBuf::from("/p/lib")));
        assert_eq!(moved(Path::new("/p/srcx"), Path::new("/p/src"), Path::new("/p/lib")), None);
    }

    #[test]
    fn a_folder_of_ones_own_as_the_trash() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        std::fs::create_dir_all(d.join("p/sub")).unwrap();
        std::fs::write(d.join("p/sub/a.txt"), "a").unwrap();
        std::fs::write(d.join("p/a.txt"), "a").unwrap();
        let to = Trash::Folder(d.join("trash"));
        trash(&d.join("p/sub"), &to).unwrap();
        trash(&d.join("p/a.txt"), &to).unwrap();
        assert!(!d.join("p/sub").exists() && !d.join("p/a.txt").exists());
        let kept: Vec<String> = std::fs::read_dir(d.join("trash")).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        assert_eq!(kept.len(), 2);
        assert!(kept.iter().any(|k| k.ends_with("-sub")) && kept.iter().any(|k| k.ends_with("-a.txt")), "{kept:?}");
        assert!(trash(&d.join("p/a.txt"), &to).is_err(), "gone already");
    }
}

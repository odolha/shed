//! The fence around an AI tab's Claude Code: where it may read and write.
//!
//! Fenced, Claude Code reads and changes only the tab's folders ("Works
//! also in" too), the caches and toolchains builds need, and what was
//! granted for a while; the rest of the home folder is hidden, and the
//! rest of the computer (system folders, `/tmp`) stays readable. Two
//! mechanisms of Claude Code's hold it, set by the keeper per tab with
//! `--settings` (`settings`), checked against Claude Code 2.1.339
//! (`CHECKED_WITH`):
//!
//! - Shell commands run in Claude Code's sandbox (`sandbox.*`: bubblewrap
//!   on Linux, which also needs socat; `sandbox-exec` on macOS), its
//!   filesystem lists made from the same roots: the home folder denied for
//!   reading (`denyRead`) with the allowed folders read back
//!   (`allowRead`, which wins inside a denied one), writes only where
//!   allowed (`allowWrite`). No way out of it (`allowUnsandboxedCommands:
//!   false`), and sandboxed commands run without asking
//!   (`autoAllowBashIfSandboxed`), so `auto` mode keeps going.
//! - Claude Code's own file tools (Read, Write, Edit, NotebookEdit, …, and
//!   MCP tools' paths) are not sandboxed: a `PreToolUse` hook, `shed hook
//!   fence`, judges each call (`judge`) against the fence the keeper keeps
//!   in a file (`Fence`, JSON), and denies with the reason Claude sees.
//!   Without a sandbox here, it also looks for paths in shell commands.
//!
//! A path's level is that of the longest root holding it (`Fence::level`):
//! a root deeper in wins, so `~/.claude` stays hidden under a whole-home
//! grant while the tab's own session folder in it is open. No root: the
//! rest of the computer, readable but not writable.

use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use shed_model::AccessGrant;

mod command;

/// The Claude Code version the settings keys, the hook's input and output,
/// and the sandbox's behaviour were checked against.
pub const CHECKED_WITH: &str = "2.1.339";

/// Caches and toolchains builds write to, under the home folder: open to
/// read and write when fenced (more with `[ai] fence_write_also`).
pub const WRITE_ALSO: &[&str] = &[
    "~/.cache",
    "~/.cargo",
    "~/.rustup",
    "~/.npm",
    "~/.nvm",
    "~/.yarn",
    "~/.pnpm-store",
    "~/.local/share/pnpm",
    "~/.bun",
    "~/.deno",
    "~/.gradle",
    "~/.m2",
    "~/.ivy2",
    "~/.sbt",
    "~/.android",
    "~/.nuget",
    "~/.pub-cache",
    "~/go/pkg",
    "~/Library/Caches",
];

/// Programs and settings tools read, under the home folder: open to read
/// when fenced (more with `[ai] fence_read_also`).
pub const READ_ALSO: &[&str] = &[
    "~/.local/bin",
    "~/.local/lib",
    "~/bin",
    "~/go/bin",
    "~/.pyenv",
    "~/.rbenv",
    "~/.sdkman",
    "~/.jdks",
    "~/.dotnet",
    "~/.gitconfig",
    "~/.config/git",
];

/// Hosts sandboxed commands reach without asking: package registries and
/// code hosts (more with `[ai] fence_domains`). Others go through Claude
/// Code's permission flow (asked, or `auto` mode's classifier).
pub const DOMAINS: &[&str] = &[
    "github.com",
    "*.github.com",
    "*.githubusercontent.com",
    "gitlab.com",
    "bitbucket.org",
    "crates.io",
    "*.crates.io",
    "static.rust-lang.org",
    "registry.npmjs.org",
    "registry.yarnpkg.com",
    "nodejs.org",
    "pypi.org",
    "files.pythonhosted.org",
    "repo.maven.apache.org",
    "repo1.maven.org",
    "plugins.gradle.org",
    "services.gradle.org",
    "dl.google.com",
    "maven.google.com",
    "proxy.golang.org",
    "sum.golang.org",
    "rubygems.org",
    "api.nuget.org",
];

/// The tools the hook is asked about (a regular expression on their
/// names): those taking paths, shell commands, and MCP tools.
pub const HOOK_TOOLS: &str = "Read|Write|Edit|MultiEdit|NotebookEdit|NotebookRead|Glob|Grep|LS|Bash|Workflow|mcp__.*";

/// What Claude Code may do in a folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Hidden,
    Read,
    Write,
}

/// Why a root is there: it changes what the sandbox gets of it and how
/// a refusal reads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RootKind {
    /// The tab's folder, or one it works also in.
    #[default]
    Folder,
    /// Granted for a while.
    Grant,
    /// A cache, a toolchain, a setting tools read.
    Tool,
    /// One of Claude Code's own (its session folder, skills, plans): for
    /// its file tools only, not for shell commands.
    Claude,
    /// A temporary folder.
    Temp,
    /// Hidden: the home folder, the fence's own files, Shed's runtime.
    Hidden,
}

/// A folder (or file) and what may be done in it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Root {
    pub path: PathBuf,
    pub level: Level,
    #[serde(default)]
    pub kind: RootKind,
    /// A grant's end (Unix seconds); none: no end of its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<u64>,
}

/// A tab's fence, as the keeper writes it for the hook (JSON).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Fence {
    /// The home folder: hidden, but for the roots in it.
    pub home: PathBuf,
    pub roots: Vec<Root>,
    /// Claude Code's sandbox runs shell commands: the hook leaves them to it.
    pub sandboxed: bool,
}

/// What a fence is made of, for a tab.
pub struct Inputs<'a> {
    pub folder: &'a Path,
    pub add_dirs: &'a [PathBuf],
    pub grants: &'a [AccessGrant],
    /// `[ai] fence_write_also` and `fence_read_also`, besides the built-in ones.
    pub write_also: &'a [String],
    pub read_also: &'a [String],
    pub home: &'a Path,
    /// Claude Code's folder (`sessions::claude_dir`).
    pub claude_dir: &'a Path,
    /// Never to be read nor written: the fence's own files, Shed's runtime folder.
    pub hidden: &'a [PathBuf],
    /// Temporary folders (`/tmp`, `$TMPDIR`), open to write.
    pub temp: &'a [PathBuf],
    pub sandboxed: bool,
    pub now: u64,
}

impl Fence {
    /// The fence for a tab: its folders, what builds need, Claude Code's own
    /// files, the grants in force, every path resolved (links followed).
    pub fn of(i: &Inputs) -> Fence {
        let home = lenient(i.home);
        let mut roots = Vec::new();
        let mut add = |path: PathBuf, level: Level, kind: RootKind, until: Option<u64>| roots.push(Root { path: lenient(&path), level, kind, until });
        add(home.clone(), Level::Hidden, RootKind::Hidden, None);
        for t in i.temp {
            add(t.clone(), Level::Write, RootKind::Temp, None);
        }
        for p in WRITE_ALSO.iter().copied().chain(i.write_also.iter().map(String::as_str)) {
            add(expand(p, &home), Level::Write, RootKind::Tool, None);
        }
        for p in READ_ALSO.iter().copied().chain(i.read_also.iter().map(String::as_str)) {
            add(expand(p, &home), Level::Read, RootKind::Tool, None);
        }
        // Claude Code's folder holds every project's sessions and copies of
        // their files: hidden, but for what this conversation needs.
        let claude = i.claude_dir;
        add(claude.to_path_buf(), Level::Hidden, RootKind::Hidden, None);
        for name in ["CLAUDE.md", "settings.json", "skills", "plugins", "agents", "commands", "output-styles"] {
            add(claude.join(name), Level::Read, RootKind::Claude, None);
        }
        for name in ["plans", "todos"] {
            add(claude.join(name), Level::Write, RootKind::Claude, None);
        }
        add(claude.join("projects").join(crate::sessions::sessions_dir(i.folder).file_name().unwrap_or_default()), Level::Write, RootKind::Claude, None);
        add(i.folder.to_path_buf(), Level::Write, RootKind::Folder, None);
        for d in i.add_dirs {
            add(d.clone(), Level::Write, RootKind::Folder, None);
        }
        for g in i.grants.iter().filter(|g| g.active(i.now)) {
            add(g.path.clone(), if g.write { Level::Write } else { Level::Read }, RootKind::Grant, g.until);
        }
        for h in i.hidden {
            add(h.clone(), Level::Hidden, RootKind::Hidden, None);
        }
        Fence { home, roots, sandboxed: i.sandboxed }
    }

    /// The fence when its file cannot be read: the tab's folders open, the
    /// rest of the home folder hidden, shell commands looked at too.
    pub fn fallback(home: &Path, inside: &[PathBuf]) -> Fence {
        let mut roots = vec![Root { path: lenient(home), level: Level::Hidden, kind: RootKind::Hidden, until: None }];
        roots.extend(inside.iter().map(|p| Root { path: lenient(p), level: Level::Write, kind: RootKind::Folder, until: None }));
        Fence { home: lenient(home), roots, sandboxed: false }
    }

    /// The roots resolved again (links may have changed since the keeper
    /// wrote them).
    pub fn resolved(mut self) -> Fence {
        self.home = lenient(&self.home);
        for r in &mut self.roots {
            r.path = lenient(&r.path);
        }
        self
    }

    /// What may be done at `path` (resolved: absolute, links followed).
    pub fn level(&self, path: &Path, now: u64) -> Level {
        self.root_of(path, now).map_or(Level::Read, |r| r.level)
    }

    /// The root that decides for `path`: the deepest holding it (at the
    /// same depth, the most open: a grant of a hidden folder opens it).
    fn root_of(&self, path: &Path, now: u64) -> Option<&Root> {
        let mut best: Option<(usize, &Root)> = None;
        for r in self.roots.iter().filter(|r| r.until.is_none_or(|u| u > now)) {
            if !path.starts_with(&r.path) {
                continue;
            }
            let depth = r.path.components().count();
            best = match best {
                Some((d, b)) if d > depth || (d == depth && b.level >= r.level) => Some((d, b)),
                _ => Some((depth, r)),
            };
        }
        best.map(|(_, r)| r)
    }

    /// Whether `path` (resolved) may be read, written, or searched (a
    /// search walks every folder below: its root must not hold the hidden
    /// home folder).
    pub fn check(&self, path: &Path, access: Access, now: u64) -> Result<(), String> {
        let level = self.level(path, now);
        let shown = path.display();
        match access {
            Access::Write if level == Level::Write => Ok(()),
            Access::Write if level == Level::Read && self.root_of(path, now).is_some_and(|r| r.kind == RootKind::Grant) => Err(format!(
                "{shown} is open to this tab for reading only (Shed's fence): ask the user to grant read & write access in Shed (Grant Access in the AI tab's menu)"
            )),
            Access::Write if level == Level::Read && !path.starts_with(&self.home) => {
                Err(format!("{shown} is outside this tab's folders (Shed's fence lets Claude change only those): ask the user to grant access in Shed (Grant Access in the AI tab's menu)"))
            }
            Access::Read | Access::Search if level >= Level::Read => {
                if access == Access::Search && self.home.starts_with(path) && self.home != path && self.level(&self.home, now) == Level::Hidden {
                    return Err(format!("Searching {shown} would go through the home folder, which Shed's fence hides from this tab: search the tab's folders instead"));
                }
                Ok(())
            }
            _ => Err(format!("{shown} is outside this tab's folders (Shed's fence): ask the user to grant access in Shed (Grant Access in the AI tab's menu)")),
        }
    }
}

/// What a tool does with a path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    Read,
    Write,
    /// Walks the folder and everything below (Glob, Grep, LS).
    Search,
}

/// `~`, `~/…` and `$HOME/…` as the home folder; a relative path is in it.
pub fn expand(p: &str, home: &Path) -> PathBuf {
    let rest = if p == "~" || p == "$HOME" {
        Some("")
    } else {
        p.strip_prefix("~/").or_else(|| p.strip_prefix("$HOME/"))
    };
    match rest {
        Some(rest) => home.join(rest),
        None => home.join(p),
    }
}

/// A path as a tool gave it, made absolute against the session's folder
/// (`~` and `$HOME` expanded) and resolved.
pub fn resolve(raw: &str, cwd: &Path, home: &Path) -> PathBuf {
    let raw = raw.replace("${HOME}", "$HOME");
    let p = if raw == "~" || raw == "$HOME" || raw.starts_with("~/") || raw.starts_with("$HOME/") {
        expand(&raw, home)
    } else {
        cwd.join(&raw)
    };
    lenient(&p)
}

/// A path with its links followed as far as it exists, and the rest (that
/// does not exist yet) taken as written, `..` and `.` resolved.
pub fn lenient(p: &Path) -> PathBuf {
    if let Ok(c) = std::fs::canonicalize(p) {
        return c;
    }
    let mut comps = p.components();
    match comps.next_back() {
        Some(Component::Normal(name)) => lenient(comps.as_path()).join(name),
        Some(Component::ParentDir) => {
            let up = lenient(comps.as_path());
            up.parent().map(Path::to_path_buf).unwrap_or(up)
        }
        Some(Component::CurDir) => lenient(comps.as_path()),
        _ if p.as_os_str().is_empty() => PathBuf::from("/"),
        _ => p.to_path_buf(),
    }
}

/// The folder a glob pattern starts in: its components before the first
/// with a wildcard.
fn glob_root(pattern: &str) -> &str {
    match pattern.find(['*', '?', '[', '{']) {
        Some(i) => match pattern[..i].rfind('/') {
            Some(0) => "/",
            Some(j) => &pattern[..j],
            None => ".",
        },
        None => pattern,
    }
}

/// Files whose change could widen the fence (Claude Code's settings, MCP
/// servers): the user is asked.
fn widens_fence(path: &Path) -> bool {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    let in_claude = path.parent().and_then(|p| p.file_name()).is_some_and(|n| n == ".claude");
    (in_claude && matches!(name, "settings.json" | "settings.local.json")) || name == ".mcp.json"
}

/// The paths a tool call names, and what it does with each (shell
/// commands apart: `command::paths`).
fn tool_paths(tool: &str, input: &Value) -> Vec<(String, Access)> {
    let s = |k: &str| input.get(k).and_then(Value::as_str).map(str::to_string);
    let mut out = Vec::new();
    match tool {
        "Write" | "Edit" | "MultiEdit" => out.extend(s("file_path").map(|p| (p, Access::Write))),
        "NotebookEdit" => out.extend(s("notebook_path").or_else(|| s("file_path")).map(|p| (p, Access::Write))),
        "Read" | "NotebookRead" => out.extend(s("file_path").or_else(|| s("notebook_path")).map(|p| (p, Access::Read))),
        "LS" => out.push((s("path").unwrap_or_else(|| ".".into()), Access::Search)),
        "Glob" => {
            out.push((s("path").unwrap_or_else(|| ".".into()), Access::Search));
            if let Some(p) = s("pattern") {
                let root = glob_root(&p);
                if root.starts_with('/') || root.starts_with('~') {
                    out.push((root.to_string(), Access::Search));
                } else if root.split('/').any(|c| c == "..") {
                    // It climbs from the folder searched.
                    out.push((format!("{}/{root}", s("path").unwrap_or_else(|| ".".into())), Access::Search));
                }
            }
        }
        "Grep" => out.push((s("path").unwrap_or_else(|| ".".into()), Access::Search)),
        "Workflow" => out.extend(s("scriptPath").map(|p| (p, Access::Read))),
        "Bash" => {}
        // MCP tools and any other: the paths they name, read at least.
        _ => {
            for key in ["file_path", "notebook_path", "path", "filePath", "filename", "file", "directory", "dir", "root", "cwd", "source", "destination", "target", "scriptPath"] {
                out.extend(s(key).map(|p| (p, Access::Read)));
            }
            if let Some(list) = input.get("paths").and_then(Value::as_array) {
                out.extend(list.iter().filter_map(Value::as_str).map(|p| (p.to_string(), Access::Read)));
            }
        }
    }
    out
}

/// What the hook says of a tool call.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Nothing to say: Claude Code's own permissions decide.
    Pass,
    Deny(String),
    /// The user is asked (with this reason).
    Ask(String),
}

impl Verdict {
    /// The hook's output (Claude Code's `PreToolUse` form), none to let
    /// the call go on to the usual permissions.
    pub fn output(&self) -> Option<Value> {
        let (decision, reason) = match self {
            Verdict::Pass => return None,
            Verdict::Deny(r) => ("deny", r),
            Verdict::Ask(r) => ("ask", r),
        };
        Some(json!({"hookSpecificOutput": {"hookEventName": "PreToolUse", "permissionDecision": decision, "permissionDecisionReason": reason}}))
    }
}

/// Judges a tool call (the hook's input: `tool_name`, `tool_input`, `cwd`)
/// against the fence.
pub fn judge(fence: &Fence, input: &Value, now: u64) -> Verdict {
    let tool = input.get("tool_name").and_then(Value::as_str).unwrap_or("");
    let empty = json!({});
    let args = input.get("tool_input").unwrap_or(&empty);
    let cwd = input.get("cwd").and_then(Value::as_str).map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/"));
    // Shell commands are the sandbox's; without one, what they name is
    // looked at. The refusal says which words of the command it is about.
    if tool == "Bash" && !fence.sandboxed {
        let command = args.get("command").and_then(Value::as_str).unwrap_or("");
        for named in command::paths(command, &cwd, &fence.home) {
            if let Err(why) = fence.check(&named.path, Access::Read, now) {
                return Verdict::Deny(format!("{why}. In the command: {}", named.raw));
            }
        }
    }
    let mut ask = None;
    for (raw, access) in tool_paths(tool, args) {
        if raw.is_empty() {
            continue;
        }
        let path = resolve(&raw, &cwd, &fence.home);
        if let Err(why) = fence.check(&path, access, now) {
            return Verdict::Deny(why);
        }
        if access == Access::Write && widens_fence(&path) {
            ask = Some(format!("{} sets what Claude Code may do, and could widen Shed's fence: allow this change?", path.display()));
        }
    }
    ask.map_or(Verdict::Pass, Verdict::Ask)
}

/// Claude Code's settings for a fenced tab (given with `--settings`): the
/// sandbox, when it can run here, and the hook (`hook`: the command that
/// runs `shed hook fence` for this tab).
pub fn settings(fence: &Fence, hook: &str, domains: &[String], now: u64) -> Value {
    let mut settings = json!({
        "hooks": {"PreToolUse": [{"matcher": HOOK_TOOLS, "hooks": [{"type": "command", "command": hook, "timeout": 10, "onFailure": "block"}]}]}
    });
    // Folders granted for reading are read without asking (`//` starts an
    // absolute path in a rule); those granted for writing are added
    // folders (`--add-dir`), which Claude Code's permissions already open.
    let granted: Vec<String> = fence
        .roots
        .iter()
        .filter(|r| r.kind == RootKind::Grant && r.level == Level::Read && r.until.is_none_or(|u| u > now))
        .map(|r| format!("Read(/{}/**)", r.path.display()))
        .collect();
    if !granted.is_empty() {
        settings["permissions"] = json!({"allow": granted});
    }
    if fence.sandboxed {
        let active = || fence.roots.iter().filter(|r| r.until.is_none_or(|u| u > now) && r.kind != RootKind::Claude);
        let list = |level: Level| -> Vec<String> {
            let mut v: Vec<String> = active().filter(|r| r.level == level).map(|r| r.path.display().to_string()).collect();
            v.dedup();
            v
        };
        let mut read: Vec<String> = active().filter(|r| r.level >= Level::Read).map(|r| r.path.display().to_string()).collect();
        read.dedup();
        let mut deny_write = list(Level::Hidden);
        deny_write.retain(|p| Path::new(p) != fence.home);
        // Claude Code's settings and MCP servers in the open folders: a
        // command must not widen the fence for the next start.
        for r in active().filter(|r| r.level == Level::Write && matches!(r.kind, RootKind::Folder | RootKind::Grant)) {
            for f in [".claude/settings.json", ".claude/settings.local.json", ".mcp.json"] {
                deny_write.push(r.path.join(f).display().to_string());
            }
        }
        let mut hosts: Vec<String> = DOMAINS.iter().map(|d| d.to_string()).chain(domains.iter().cloned()).collect();
        hosts.dedup();
        settings["sandbox"] = json!({
            "enabled": true,
            "failIfUnavailable": true,
            "autoAllowBashIfSandboxed": true,
            "allowUnsandboxedCommands": false,
            "filesystem": {
                "denyRead": list(Level::Hidden),
                "allowRead": read,
                "allowWrite": list(Level::Write),
                "denyWrite": deny_write,
            },
            "network": {"allowedDomains": hosts},
        });
    }
    settings
}

/// What Claude is told of its fence at the start (`--append-system-prompt`):
/// where it may work, what is hidden, and to ask the user for more.
/// `when` writes a time as the clock here reads it.
pub fn note(fence: &Fence, now: u64, when: impl Fn(u64) -> String) -> String {
    let home = fence.home.display();
    let paths = |kind: RootKind| -> Vec<String> { fence.roots.iter().filter(|r| r.kind == kind).map(|r| r.path.display().to_string()).collect() };
    let mut text = format!(
        "Shed (the app running this conversation) fences you: you may read and change files only in {}. \
         Caches and toolchains are open too ({}), and system folders outside {home} can be read. \
         The rest of the home folder ({home}), other projects included, is hidden from your file tools and shell commands.",
        paths(RootKind::Folder).join(", "),
        WRITE_ALSO.iter().take(6).copied().collect::<Vec<_>>().join(", ") + ", …",
    );
    let grants: Vec<String> = fence
        .roots
        .iter()
        .filter(|r| r.kind == RootKind::Grant && r.until.is_none_or(|u| u > now))
        .map(|r| {
            let what = if r.level == Level::Write { "read and change" } else { "read" };
            match r.until {
                Some(u) => format!("you may {what} {} until {}", r.path.display(), when(u)),
                None => format!("you may {what} {} for now", r.path.display()),
            }
        })
        .collect();
    if !grants.is_empty() {
        text.push_str(&format!(" The user granted more for a while: {}.", grants.join("; ")));
    }
    if fence.sandboxed {
        text.push_str(" Shell commands run in Claude Code's sandbox: package registries are reachable, other hosts need approval.");
    }
    text.push_str(
        " If a task needs files elsewhere, stop and ask the user to grant access in Shed (Grant Access, in the AI tab's menu): \
         they can open a folder for reading, or reading and writing, for a while. Do not try to get around the fence.",
    );
    text
}

/// The hook's command for a tab (`sh -c` runs it): `shed hook fence`
/// with the fence's file, and the tab's folders for when that cannot be
/// read.
pub fn hook_command(shed: &Path, state: &Path, inside: &[PathBuf]) -> String {
    let quote = |w: &str| format!("'{}'", w.replace('\'', "'\\''"));
    let mut words = vec![shed.display().to_string(), "hook".into(), "fence".into(), "--state".into(), state.display().to_string()];
    for d in inside {
        words.push("--inside".into());
        words.push(d.display().to_string());
    }
    words.iter().map(|w| quote(w)).collect::<Vec<_>>().join(" ")
}

/// Whether Claude Code's sandbox can run here: on Linux it needs
/// bubblewrap (`bwrap`) and `socat` on the `PATH`; macOS has
/// `sandbox-exec`.
pub fn sandbox_available() -> bool {
    if cfg!(target_os = "macos") {
        return Path::new("/usr/bin/sandbox-exec").exists();
    }
    let path = std::env::var_os("PATH").unwrap_or_default();
    let found = |name: &str| std::env::split_paths(&path).any(|d| d.join(name).is_file());
    found("bwrap") && found("socat")
}

/// The temporary folders a fenced Claude Code may write in: `/tmp`, and
/// `$TMPDIR` when elsewhere (macOS).
pub fn temp_dirs() -> Vec<PathBuf> {
    let mut dirs = vec![PathBuf::from("/tmp")];
    if let Some(t) = std::env::var_os("TMPDIR").map(PathBuf::from).filter(|t| t.is_absolute() && !t.starts_with("/tmp")) {
        dirs.push(t);
    }
    dirs
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A home folder with two projects, a cache and Claude Code's folder.
    struct World {
        _dir: tempfile::TempDir,
        home: PathBuf,
    }

    fn world() -> World {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().canonicalize().unwrap().join("home");
        for d in ["Work/proj/src", "Work/also", "Work/other", ".cache", ".claude/projects/x", ".claude/skills", ".config/shed", "state/ai-fence"] {
            std::fs::create_dir_all(home.join(d)).unwrap();
        }
        std::fs::write(home.join("Work/other/secret.txt"), "secret").unwrap();
        std::fs::write(home.join(".claude/.credentials.json"), "{}").unwrap();
        World { _dir: dir, home }
    }

    fn fence(w: &World, grants: &[AccessGrant], sandboxed: bool) -> Fence {
        let home = &w.home;
        Fence::of(&Inputs {
            folder: &home.join("Work/proj"),
            add_dirs: &[home.join("Work/also")],
            grants,
            write_also: &["~/.stack".into()],
            read_also: &[],
            home,
            claude_dir: &home.join(".claude"),
            hidden: &[home.join("state/ai-fence")],
            temp: &[PathBuf::from("/tmp")],
            sandboxed,
            now: 100,
        })
    }

    fn call(tool: &str, input: Value, cwd: &Path) -> Value {
        json!({"session_id": "s", "cwd": cwd, "hook_event_name": "PreToolUse", "permission_mode": "auto", "tool_name": tool, "tool_input": input, "tool_use_id": "t"})
    }

    #[test]
    fn inside_is_open_outside_hidden() {
        let w = world();
        let f = fence(&w, &[], true);
        let h = &w.home;
        assert_eq!(f.level(&h.join("Work/proj/src/main.rs"), 100), Level::Write);
        assert_eq!(f.level(&h.join("Work/also/x"), 100), Level::Write, "Works also in");
        assert_eq!(f.level(&h.join("Work/other/secret.txt"), 100), Level::Hidden);
        assert_eq!(f.level(&h.join("Work"), 100), Level::Hidden, "the folder above the project");
        assert_eq!(f.level(h, 100), Level::Hidden);
        assert_eq!(f.level(Path::new("/usr/include/stdio.h"), 100), Level::Read, "system folders stay readable");
        assert!(f.check(Path::new("/usr/include/stdio.h"), Access::Write, 100).is_err(), "but not writable");
        assert_eq!(f.level(&h.join(".cache/cargo"), 100), Level::Write, "caches");
        assert_eq!(f.level(&h.join(".stack/x"), 100), Level::Write, "fence_write_also");
        assert_eq!(f.level(Path::new("/tmp/build"), 100), Level::Write);
        // Claude Code's own: its session folder and skills, not other projects' sessions nor the credentials.
        let own = h.join(".claude/projects").join(crate::sessions::sessions_dir(&h.join("Work/proj")).file_name().unwrap());
        assert_eq!(f.level(&own.join("s/tool-results/x.txt"), 100), Level::Write);
        assert_eq!(f.level(&h.join(".claude/skills/a/SKILL.md"), 100), Level::Read);
        assert_eq!(f.level(&h.join(".claude/projects/x/y.jsonl"), 100), Level::Hidden);
        assert_eq!(f.level(&h.join(".claude/.credentials.json"), 100), Level::Hidden);
        assert_eq!(f.level(&h.join("state/ai-fence/1.json"), 100), Level::Hidden, "the fence's own files");
    }

    #[test]
    fn the_hook_denies_outside_and_lets_inside_pass() {
        let w = world();
        let f = fence(&w, &[], true);
        let proj = w.home.join("Work/proj");
        let other = w.home.join("Work/other/secret.txt");
        let deny = |v: Verdict| matches!(v, Verdict::Deny(why) if why.contains("Shed's fence"));
        assert!(deny(judge(&f, &call("Read", json!({"file_path": other}), &proj), 100)));
        assert!(deny(judge(&f, &call("Write", json!({"file_path": w.home.join("Work/other/new.txt"), "content": "x"}), &proj), 100)));
        assert!(deny(judge(&f, &call("Edit", json!({"file_path": "../other/secret.txt", "old_string": "a", "new_string": "b"}), &proj), 100)), "relative to the session's folder");
        assert!(deny(judge(&f, &call("NotebookEdit", json!({"notebook_path": w.home.join("Work/other/n.ipynb")}), &proj), 100)));
        assert!(deny(judge(&f, &call("Read", json!({"file_path": "~/Work/other/secret.txt"}), &proj), 100)), "~ is the home folder");
        assert!(deny(judge(&f, &call("Grep", json!({"pattern": "x", "path": w.home.join("Work")}), &proj), 100)));
        assert!(deny(judge(&f, &call("Glob", json!({"pattern": format!("{}/Work/*/src/*.rs", w.home.display())}), &proj), 100)));
        assert!(deny(judge(&f, &call("Grep", json!({"pattern": "x", "path": "/"}), &proj), 100)), "a search from / walks the home folder");
        assert!(deny(judge(&f, &call("mcp__fs__read_file", json!({"path": other}), &proj), 100)), "MCP tools' paths");
        assert_eq!(judge(&f, &call("Read", json!({"file_path": proj.join("src/main.rs")}), &proj), 100), Verdict::Pass);
        assert_eq!(judge(&f, &call("Write", json!({"file_path": "src/new.rs", "content": ""}), &proj), 100), Verdict::Pass);
        assert_eq!(judge(&f, &call("Grep", json!({"pattern": "x"}), &proj), 100), Verdict::Pass, "the session's folder by default");
        assert_eq!(judge(&f, &call("Read", json!({"file_path": "/etc/hostname"}), &proj), 100), Verdict::Pass);
        assert_eq!(judge(&f, &call("Agent", json!({"prompt": "look at ~/Work/other"}), &proj), 100), Verdict::Pass, "no paths to judge");
        // Sandboxed, shell commands are the sandbox's; without one, the hook looks at their paths.
        let cat = call("Bash", json!({"command": "cat ~/Work/other/secret.txt"}), &proj);
        assert_eq!(judge(&f, &cat, 100), Verdict::Pass);
        let bare = fence(&w, &[], false);
        assert!(deny(judge(&bare, &cat, 100)));
        assert!(deny(judge(&bare, &call("Bash", json!({"command": "cd ../other && ls"}), &proj), 100)));
        assert!(deny(judge(&bare, &call("Bash", json!({"command": "grep -r key \"${HOME}/Work/other\""}), &proj), 100)));
        assert_eq!(judge(&bare, &call("Bash", json!({"command": "cargo build --manifest-path=./Cargo.toml && ls /usr/lib | head; ~/.cargo/bin/cargo fmt"}), &proj), 100), Verdict::Pass);
        assert_eq!(judge(&bare, &call("Bash", json!({"command": "sed -n '/fn main/p' src/main.rs"}), &proj), 100), Verdict::Pass);
        // Claude Code's settings in the project: the user is asked.
        assert!(matches!(judge(&f, &call("Write", json!({"file_path": ".claude/settings.local.json", "content": "{}"}), &proj), 100), Verdict::Ask(_)));
        // Its output, in Claude Code's form.
        let out = Verdict::Deny("no".into()).output().unwrap();
        assert_eq!(out, json!({"hookSpecificOutput": {"hookEventName": "PreToolUse", "permissionDecision": "deny", "permissionDecisionReason": "no"}}));
        assert_eq!(Verdict::Pass.output(), None, "passing says nothing, so the usual permissions still apply");
    }

    #[test]
    fn links_and_dots_cannot_climb_out() {
        let w = world();
        let proj = w.home.join("Work/proj");
        std::os::unix::fs::symlink(w.home.join("Work/other"), proj.join("link")).unwrap();
        let f = fence(&w, &[], true);
        assert!(matches!(judge(&f, &call("Read", json!({"file_path": proj.join("link/secret.txt")}), &proj), 100), Verdict::Deny(_)), "a link out of the folder");
        assert!(matches!(judge(&f, &call("Write", json!({"file_path": proj.join("link/new.txt"), "content": ""}), &proj), 100), Verdict::Deny(_)), "a new file behind a link");
        assert!(matches!(judge(&f, &call("Read", json!({"file_path": proj.join("src/../../other/secret.txt")}), &proj), 100), Verdict::Deny(_)));
        assert!(matches!(judge(&f, &call("Read", json!({"file_path": proj.join("nope/../../other/secret.txt")}), &proj), 100), Verdict::Deny(_)), "through a folder that is not there");
        assert_eq!(judge(&f, &call("Read", json!({"file_path": proj.join("src/../src/./main.rs")}), &proj), 100), Verdict::Pass);
        assert_eq!(lenient(Path::new("/a/b/../c/./d")), PathBuf::from("/a/c/d"));
    }

    #[test]
    fn grants_open_more_for_a_while() {
        let w = world();
        let other = w.home.join("Work/other");
        let read = AccessGrant { path: other.clone(), write: false, until: Some(200), this_session: false, at: 1 };
        let f = fence(&w, std::slice::from_ref(&read), true);
        let at = |now| judge(&f, &call("Read", json!({"file_path": other.join("secret.txt")}), &w.home.join("Work/proj")), now);
        assert_eq!(at(150), Verdict::Pass, "read granted");
        assert!(matches!(at(200), Verdict::Deny(_)), "and over at its end");
        let write = judge(&f, &call("Write", json!({"file_path": other.join("n.txt"), "content": ""}), &w.home.join("Work/proj")), 150);
        assert!(matches!(&write, Verdict::Deny(why) if why.contains("reading only")), "{write:?}");
        let rw = AccessGrant { write: true, until: None, ..read.clone() };
        let f = fence(&w, &[rw], true);
        assert_eq!(f.level(&other.join("n.txt"), 10_000), Level::Write);
        // The whole home folder: open, but Claude Code's folder and the fence's files stay hidden.
        let home = AccessGrant { path: w.home.clone(), write: false, until: None, this_session: true, at: 1 };
        let f = fence(&w, &[home], true);
        assert_eq!(f.level(&other.join("secret.txt"), 100), Level::Read);
        assert_eq!(f.level(&w.home.join(".claude/.credentials.json"), 100), Level::Hidden);
        assert_eq!(f.level(&w.home.join("state/ai-fence/1.json"), 100), Level::Hidden);
        assert_eq!(judge(&f, &call("Grep", json!({"pattern": "x", "path": "~"}), &w.home.join("Work/proj")), 100), Verdict::Pass);
        // Grants gone by: not in the fence at all.
        let old = AccessGrant { path: other.clone(), write: true, until: Some(50), this_session: false, at: 1 };
        assert!(!fence(&w, &[old], true).roots.iter().any(|r| r.kind == RootKind::Grant));
    }

    #[test]
    fn the_fence_file_round_trips_and_has_a_fallback() {
        let w = world();
        let f = fence(&w, &[], true);
        let text = serde_json::to_string(&f).unwrap();
        assert_eq!(serde_json::from_str::<Fence>(&text).unwrap().resolved(), f);
        // Unreadable: the tab's folders open, the rest of the home folder not.
        let fb = Fence::fallback(&w.home, &[w.home.join("Work/proj")]);
        let proj = w.home.join("Work/proj");
        assert_eq!(judge(&fb, &call("Read", json!({"file_path": "src/main.rs"}), &proj), 100), Verdict::Pass);
        assert!(matches!(judge(&fb, &call("Read", json!({"file_path": "../other/secret.txt"}), &proj), 100), Verdict::Deny(_)));
        assert!(matches!(judge(&fb, &call("Bash", json!({"command": "cat ../other/secret.txt"}), &proj), 100), Verdict::Deny(_)), "commands looked at too");
    }

    /// The settings Claude Code is started with, in the shape its version
    /// `CHECKED_WITH` takes (checked by running it offline, see
    /// tools/fence-check.sh): keys, the hook's form, the sandbox's lists.
    #[test]
    fn the_settings_are_in_claude_codes_shape() {
        assert_eq!(CHECKED_WITH, "2.1.339");
        let w = world();
        let grant = AccessGrant { path: w.home.join("Work/other"), write: false, until: Some(500), this_session: false, at: 1 };
        let f = fence(&w, &[grant], true);
        let s = settings(&f, "'/usr/bin/shed' 'hook' 'fence'", &["*.example.com".into()], 100);
        let hook = &s["hooks"]["PreToolUse"][0];
        assert_eq!(hook["matcher"], HOOK_TOOLS);
        assert_eq!(hook["hooks"][0], json!({"type": "command", "command": "'/usr/bin/shed' 'hook' 'fence'", "timeout": 10, "onFailure": "block"}));
        let sb = &s["sandbox"];
        for (k, v) in [("enabled", true), ("failIfUnavailable", true), ("autoAllowBashIfSandboxed", true), ("allowUnsandboxedCommands", false)] {
            assert_eq!(sb[k], json!(v), "{k}");
        }
        let list = |k: &str| sb["filesystem"][k].as_array().unwrap().iter().map(|v| v.as_str().unwrap().to_string()).collect::<Vec<_>>();
        let h = |p: &str| w.home.join(p).display().to_string();
        assert!(list("denyRead").contains(&w.home.display().to_string()));
        for p in ["Work/proj", "Work/also", ".cache", "Work/other"] {
            assert!(list("allowRead").contains(&h(p)), "{p} readable");
        }
        assert!(list("allowWrite").contains(&h("Work/proj")) && list("allowWrite").contains(&"/tmp".to_string()));
        assert!(!list("allowWrite").contains(&h("Work/other")), "a read grant is not for writing");
        assert!(!list("allowRead").iter().any(|p| p.contains(".claude")), "Claude Code's own files are for its file tools only");
        assert!(list("denyWrite").contains(&h("state/ai-fence")) && list("denyWrite").contains(&h("Work/proj/.claude/settings.local.json")));
        let hosts = sb["network"]["allowedDomains"].as_array().unwrap();
        assert!(hosts.contains(&json!("crates.io")) && hosts.contains(&json!("*.example.com")));
        assert!(!hosts.contains(&json!("*")), "a bare * is not taken in allowedDomains");
        assert_eq!(s["permissions"]["allow"], json!([format!("Read(/{}/**)", h("Work/other"))]), "a read grant is read without asking");
        // No sandbox here: only the hook.
        assert!(settings(&fence(&w, &[], false), "x", &[], 100).get("sandbox").is_none());
        // Once the grant is over, it is out of the lists.
        let later = settings(&f, "x", &[], 600);
        assert!(!later["sandbox"]["filesystem"]["allowRead"].as_array().unwrap().contains(&json!(h("Work/other"))));
    }

    #[test]
    fn claude_is_told_of_its_fence() {
        let w = world();
        let grant = AccessGrant { path: w.home.join("Work/other"), write: true, until: Some(500), this_session: false, at: 1 };
        let text = note(&fence(&w, &[grant], true), 100, |t| format!("T{t}"));
        assert!(text.contains(&w.home.join("Work/proj").display().to_string()) && text.contains("Work/also"));
        assert!(text.contains(&format!("you may read and change {} until T500", w.home.join("Work/other").display())), "{text}");
        assert!(text.contains("grant access in Shed"));
    }

    #[test]
    fn the_hook_command_is_quoted_for_the_shell() {
        let c = hook_command(Path::new("/opt/my shed/shed"), Path::new("/s/1.json"), &[PathBuf::from("/w/it's")]);
        assert_eq!(c, r#"'/opt/my shed/shed' 'hook' 'fence' '--state' '/s/1.json' '--inside' '/w/it'\''s'"#);
    }

    #[test]
    fn glob_roots_and_command_paths() {
        assert_eq!(glob_root("/a/b/*/c"), "/a/b");
        assert_eq!(glob_root("/*.rs"), "/");
        assert_eq!(glob_root("src/**/*.rs"), "src");
        assert_eq!(glob_root("/a/b"), "/a/b");
        let named = command::paths("cat '/x/y' ~/z | grep -r q ../w; make ok --path=/p:/q", Path::new("/c/d"), Path::new("/h"));
        let paths: Vec<_> = named.iter().map(|n| n.path.display().to_string()).collect();
        assert_eq!(paths, ["/x/y", "/h/z", "/c/w", "/p", "/q"]);
        assert_eq!(named[2].raw, "../w");
    }

    /// Without a sandbox, commands that stay in the tab's folders are not
    /// refused for what only looks like a way out.
    #[test]
    fn commands_that_stay_inside_pass() {
        let w = world();
        let proj = w.home.join("Work/proj");
        std::fs::create_dir_all(proj.join("web/src")).unwrap();
        std::fs::create_dir_all(proj.join("My Docs")).unwrap();
        let f = fence(&w, &[], false);
        let text = include_str!("fence/inside.txt").replace("@HOME@", &w.home.display().to_string());
        let commands: Vec<&str> = text.split("\n----\n").map(str::trim_end).collect();
        assert!(commands.len() > 25);
        let refused: Vec<_> = commands
            .iter()
            .filter_map(|c| match judge(&f, &call("Bash", json!({"command": c}), &proj), 100) {
                Verdict::Pass => None,
                v => Some(format!("{c}\n    {v:?}")),
            })
            .collect();
        assert!(refused.is_empty(), "{} of {} refused:\n{}", refused.len(), commands.len(), refused.join("\n"));
    }

    /// And those that go out still are.
    #[test]
    fn commands_that_go_out_are_refused() {
        let w = world();
        let proj = w.home.join("Work/proj");
        std::fs::create_dir_all(proj.join("web")).unwrap();
        std::os::unix::fs::symlink(w.home.join("Work/other"), proj.join("link")).unwrap();
        let f = fence(&w, &[], false);
        let text = include_str!("fence/outside.txt").replace("@HOME@", &w.home.display().to_string());
        let commands: Vec<&str> = text.split("\n----\n").map(str::trim_end).collect();
        assert!(commands.len() > 35);
        let passed: Vec<_> = commands.iter().filter(|c| judge(&f, &call("Bash", json!({"command": c}), &proj), 100) == Verdict::Pass).collect();
        assert!(passed.is_empty(), "{} of {} let out:\n{passed:#?}", passed.len(), commands.len());
        // The refusal says what in the command it is about.
        let v = judge(&f, &call("Bash", json!({"command": "cd web && cat ../../other/secret.txt"}), &proj), 100);
        assert!(matches!(&v, Verdict::Deny(why) if why.ends_with("In the command: ../../other/secret.txt")), "{v:?}");
        // A Glob pattern that climbs.
        assert!(matches!(judge(&f, &call("Glob", json!({"pattern": "../other/*"}), &proj), 100), Verdict::Deny(_)));
        assert_eq!(judge(&f, &call("Glob", json!({"pattern": "../src/*", "path": "web"}), &proj), 100), Verdict::Pass);
    }

    /// Whatever the command, it is read to its end.
    #[test]
    fn odd_commands_are_read_too() {
        for c in ["", "'", "\"", "$(", "`", "((((", "))))", "cat <<", "cat <<EOF", "a <<E\n$(", "\\", "${", "$((1+2", "a |", "&&", "x > ", "\"$(\"$(\"", "é 'ü' ..", "cd", "popd", "eval", "bash -c"] {
            command::paths(c, Path::new("/c"), Path::new("/h"));
        }
        command::paths(&"$(".repeat(5000), Path::new("/c"), Path::new("/h"));
        command::paths(&"(".repeat(5000), Path::new("/c"), Path::new("/h"));
    }
}

//! A folder's Claude Code sessions, as Claude Code saves them:
//! `~/.claude/projects/<folder, its separators as dashes>/<id>.jsonl`.

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::Transcript;

/// Sessions that Shed's own `> request` prompt made start with this.
pub const SHED_PROMPT_PREAMBLE: &str = "You are the AI prompt of Shed";

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionInfo {
    pub id: String,
    /// Claude Code's own title for it, else the first prompt.
    pub title: String,
    /// Unix seconds.
    pub modified: u64,
    pub branch: Option<String>,
    /// How many prompts it has.
    pub prompts: usize,
    /// The session it came from, when it goes on from one: continued (Claude
    /// Code starts a new file for that) or branched (an earlier message edited).
    pub parent: Option<String>,
    /// How many of the parent's prompts came before it.
    pub from: usize,
    /// It went on from before the parent's end (an earlier message edited),
    /// rather than from its end (continued).
    pub branched: bool,
    /// How deep under its first ancestor it is listed.
    pub depth: usize,
    /// The whole conversation's prompts, once each, with those of the
    /// sessions it goes on from.
    pub whole: usize,
    /// Forked on purpose from another session (Shed's Fork, or Duplicate
    /// Tab, as Shed noted it): a conversation of its own, listed apart from
    /// that one (no `parent`), with what went on from it under it.
    #[serde(default)]
    pub fork: Option<ForkOf>,
}

/// The session a fork was made from.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ForkOf {
    /// Its id (it may be gone).
    pub of: String,
    /// Its title, as now, else as last known.
    pub title: String,
    /// How many of its prompts the fork goes on after, when known.
    pub after: Option<usize>,
}

impl ForkOf {
    /// As the sessions lists say it: `⑂ fork of “Title” · after #3`.
    pub fn label(&self) -> String {
        let mut out = String::from("⑂ fork");
        if !self.title.is_empty() {
            let mut short: String = self.title.chars().take(40).collect();
            if self.title.chars().count() > 40 {
                short.push('…');
            }
            out.push_str(&format!(" of “{short}”"));
        }
        if let Some(n) = self.after {
            out.push_str(&format!(" · after #{n}"));
        }
        out
    }
}

/// Where a session Shed started came from, as Shed noted it. Claude Code
/// marks no fork in its files: a fork's file is a copy of the session it
/// forks (the same message ids) going on, like a copy an edited message
/// makes, so only Shed knows which copies were forks. Kept beside Claude
/// Code's files in `ORIGINS_FILE`, never in them.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Origin {
    /// The session it was started from (`--resume <of> --fork-session`).
    pub of: String,
    /// A fork made on purpose: a conversation of its own. Else an earlier
    /// message edited: a branch of the same conversation.
    #[serde(default)]
    pub fork: bool,
    /// The original's title and how many of its prompts the fork goes on
    /// after, as last known: shown once the original is gone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<usize>,
    /// When it was noted (Unix seconds).
    #[serde(default)]
    pub at: u64,
}

/// Shed's notes of where the sessions of a sessions folder came from, by
/// session id, in that folder (Claude Code reads only its `.jsonl` files).
pub const ORIGINS_FILE: &str = "shed-lineage.json";

#[derive(Default, Serialize, Deserialize)]
struct Origins {
    #[serde(default)]
    sessions: std::collections::BTreeMap<String, Origin>,
}

fn read_origins(dir: &Path) -> Origins {
    std::fs::read(dir.join(ORIGINS_FILE)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// Changes the notes, one change at a time (the keeper is the only one
/// writing them), written whole to a new file put in place.
fn change_origins(dir: &Path, change: impl FnOnce(&mut Origins) -> bool) -> std::io::Result<()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _held = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut origins = read_origins(dir);
    if !change(&mut origins) {
        return Ok(());
    }
    std::fs::create_dir_all(dir)?;
    let tmp = dir.join(format!(".{ORIGINS_FILE}.{}", std::process::id()));
    std::fs::write(&tmp, serde_json::to_vec_pretty(&origins).map_err(std::io::Error::other)?)?;
    std::fs::rename(&tmp, dir.join(ORIGINS_FILE))
}

/// Notes that Shed started session `id` from `of` with `--fork-session`:
/// a fork made on purpose (`fork`), else an earlier message edited. A
/// fork keeps the original's title, to name it once it is gone.
pub fn note_origin(folder: &Path, id: &str, of: &str, fork: bool) -> std::io::Result<()> {
    note_origin_in(&sessions_dir(folder), id, of, fork)
}

pub(crate) fn note_origin_in(dir: &Path, id: &str, of: &str, fork: bool) -> std::io::Result<()> {
    if !is_session_id(id) || !is_session_id(of) || id == of {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "not a session id"));
    }
    let title = fork.then(|| read_info(&dir.join(format!("{of}.jsonl"))).map(|(s, _)| s.title)).flatten();
    let at = std::time::SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let origin = Origin { of: of.to_string(), fork, title, after: None, at };
    change_origins(dir, |o| {
        o.sessions.insert(id.to_string(), origin);
        true
    })
}

/// Before sessions go (`gone`), the forks made from them that stay keep
/// what to show of them: their title, and where they went on.
pub fn keep_fork_marks(folder: &Path, listed: &[SessionInfo], gone: &[String]) -> std::io::Result<()> {
    keep_fork_marks_in(&sessions_dir(folder), listed, gone)
}

fn keep_fork_marks_in(dir: &Path, listed: &[SessionInfo], gone: &[String]) -> std::io::Result<()> {
    let marks: Vec<(&String, &ForkOf)> = listed.iter().filter(|s| !gone.contains(&s.id)).filter_map(|s| Some((&s.id, s.fork.as_ref()?))).filter(|(_, f)| gone.contains(&f.of)).collect();
    if marks.is_empty() {
        return Ok(());
    }
    change_origins(dir, |o| {
        let mut changed = false;
        for (id, f) in marks {
            if let Some(rec) = o.sessions.get_mut(id) {
                let title = (!f.title.is_empty()).then(|| f.title.clone()).or(rec.title.take());
                changed |= rec.title != title || rec.after != f.after.or(rec.after);
                rec.title = title;
                rec.after = f.after.or(rec.after);
            }
        }
        changed
    })
}

/// What a session file says about where it comes from.
#[derive(Default)]
struct Lineage {
    /// When its first message was written (RFC 3339, so it sorts).
    started: String,
    /// The message its first message follows, in another file when continued.
    first_parent: Option<String>,
    /// Every message id: its place among the file's messages, and how many
    /// prompts were made up to it.
    ids: std::collections::HashMap<String, (usize, usize)>,
    /// The prompts' message ids, in order.
    prompt_ids: Vec<String>,
}

/// Only what lineage needs from a record, without the rest of it.
#[derive(Deserialize)]
struct Record {
    uuid: Option<String>,
    #[serde(rename = "parentUuid")]
    parent: Option<String>,
    timestamp: Option<String>,
}

/// Where Claude Code keeps its settings and sessions: `CLAUDE_CONFIG_DIR`,
/// else `~/.claude`.
pub fn claude_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("CLAUDE_CONFIG_DIR") {
        return dir.into();
    }
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default().join(".claude")
}

/// The folder Claude Code keeps a working folder's sessions in.
pub fn sessions_dir(folder: &Path) -> PathBuf {
    let name: String = folder.to_string_lossy().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    claude_dir().join("projects").join(name)
}

/// A folder's sessions, newest first, without the ones Shed's `>` prompt
/// made and without empty ones.
pub fn list_sessions(folder: &Path) -> Vec<SessionInfo> {
    list_in(&sessions_dir(folder))
}

pub(crate) fn list_in(dir: &Path) -> Vec<SessionInfo> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let found: Vec<(SessionInfo, Lineage)> = entries
        .filter_map(Result::ok)
        .filter(|e| e.path().extension().is_some_and(|x| x == "jsonl"))
        .filter_map(|e| read_info(&e.path()))
        .collect();
    as_tree(link(found, &read_origins(dir)))
}

/// Finds each session's parent (`parents`): the one Shed started it from,
/// when it noted that, else the one holding the message its first message
/// follows (continued), else the older one holding its first prompt
/// (branched, with the prompts both have). A fork Shed made has none: it is
/// a conversation of its own, marked with what it was forked from.
fn link(found: Vec<(SessionInfo, Lineage)>, origins: &Origins) -> Vec<SessionInfo> {
    let parents = parents(&found, origins);
    let mut out: Vec<SessionInfo> = found
        .iter()
        .enumerate()
        .zip(&parents)
        .map(|((i, (info, _)), p)| {
            let mut info = info.clone();
            if let Some(p) = p {
                let parent = &found[p.parent].0;
                info.parent = Some(parent.id.clone());
                info.from = p.prompts;
                info.branched = p.prompts < parent.prompts;
            } else if let Some(rec) = fork_origin(&found, i, origins) {
                // Named by the original as it is now, else as last known.
                let original = found.iter().position(|(s, _)| s.id == rec.of);
                info.fork = Some(ForkOf {
                    of: rec.of.clone(),
                    title: original.map(|j| found[j].0.title.clone()).or(rec.title.clone()).unwrap_or_default(),
                    after: original.and_then(|j| joint(&found, i, j)).map(|j| j.prompts).or(rec.after),
                });
            }
            info
        })
        .collect();
    // The whole conversation's prompts, once each: its own, and those of the
    // sessions it goes on from, up to where it does.
    for (i, info) in out.iter_mut().enumerate() {
        let mut seen: std::collections::HashSet<&String> = found[i].1.prompt_ids.iter().collect();
        let mut at = i;
        let mut hops = 0;
        while let Some(p) = &parents[at]
            && hops < 64
        {
            let pl = &found[p.parent].1;
            seen.extend(pl.prompt_ids.iter().filter(|id| pl.ids.get(*id).is_some_and(|(n, _)| *n <= p.cut)));
            at = p.parent;
            hops += 1;
        }
        info.whole = seen.len();
    }
    out
}

/// Where a session goes on from another.
struct Joint {
    /// Its index among the sessions read.
    parent: usize,
    /// The last of the parent's messages that is part of it (by place).
    cut: usize,
    /// How many of the parent's prompts come before it goes on.
    prompts: usize,
}

/// The fork Shed noted session `i` to be, if it is one that stands on its
/// own: its file holds its beginning (Claude Code copies the session it
/// forks), so it reads without the original's. One that goes on from a
/// message in another file stays under it, as any continuation.
fn fork_origin<'a>(found: &[(SessionInfo, Lineage)], i: usize, origins: &'a Origins) -> Option<&'a Origin> {
    let (info, lin) = &found[i];
    origins.sessions.get(&info.id).filter(|o| o.fork && lin.first_parent.is_none() && !lin.started.is_empty())
}

/// Each session's parent: none for a fork Shed made; else the one Shed
/// started it from, when it noted that; else the one holding the message
/// its first message follows, else an older one holding its first prompt
/// (with the most messages both have; the earliest of those). And where in
/// it the session goes on (past every message both have).
fn parents(found: &[(SessionInfo, Lineage)], origins: &Origins) -> Vec<Option<Joint>> {
    (0..found.len())
        .map(|i| {
            if fork_origin(found, i, origins).is_some() {
                return None;
            }
            let (info, lin) = &found[i];
            let noted = origins.sessions.get(&info.id).and_then(|o| found.iter().position(|(s, _)| s.id == o.of)).filter(|j| *j != i).and_then(|j| joint(found, i, j));
            if noted.is_some() {
                return noted;
            }
            let others = || found.iter().enumerate().filter(move |(j, _)| *j != i);
            let parent = lin
                .first_parent
                .as_ref()
                .and_then(|p| others().filter(|(_, (_, ol))| ol.ids.contains_key(p)).min_by(|a, b| a.1.1.started.cmp(&b.1.1.started)))
                .or_else(|| {
                    let first = lin.prompt_ids.first()?;
                    others()
                        .filter(|(_, (_, ol))| ol.started < lin.started && ol.ids.contains_key(first))
                        .max_by_key(|(_, (_, ol))| (lin.ids.keys().filter(|k| ol.ids.contains_key(*k)).count(), std::cmp::Reverse(ol.started.clone())))
                })?;
            joint(found, i, parent.0)
        })
        .collect()
}

/// Where session `i` goes on from session `j`: past every message both
/// have, or the one its first message follows; none if they share nothing.
fn joint(found: &[(SessionInfo, Lineage)], i: usize, j: usize) -> Option<Joint> {
    let (lin, pl) = (&found[i].1, &found[j].1);
    let shared = lin.ids.keys().filter_map(|k| pl.ids.get(k)).copied();
    let follows = lin.first_parent.as_ref().and_then(|f| pl.ids.get(f)).copied();
    let (cut, prompts) = shared.chain(follows).max_by_key(|(n, _)| *n)?;
    Some(Joint { parent: j, cut, prompts })
}

/// Each session under the one it came from, the most recently changed
/// first at each level (a family by its most recent).
fn as_tree(sessions: Vec<SessionInfo>) -> Vec<SessionInfo> {
    let ids: std::collections::HashSet<String> = sessions.iter().map(|s| s.id.clone()).collect();
    let latest = |s: &SessionInfo| -> u64 {
        // A session and everything under it.
        let mut newest = s.modified;
        let mut stack = vec![s.id.clone()];
        let mut seen = std::collections::HashSet::new();
        while let Some(id) = stack.pop() {
            if !seen.insert(id.clone()) {
                continue;
            }
            for c in sessions.iter().filter(|c| c.parent.as_deref() == Some(&id)) {
                newest = newest.max(c.modified);
                stack.push(c.id.clone());
            }
        }
        newest
    };
    let mut out = Vec::with_capacity(sessions.len());
    let mut placed = std::collections::HashSet::new();
    fn place(s: &SessionInfo, depth: usize, all: &[SessionInfo], latest: &dyn Fn(&SessionInfo) -> u64, placed: &mut std::collections::HashSet<String>, out: &mut Vec<SessionInfo>) {
        if !placed.insert(s.id.clone()) {
            return;
        }
        out.push(SessionInfo { depth, ..s.clone() });
        let mut children: Vec<&SessionInfo> = all.iter().filter(|c| c.parent.as_deref() == Some(&s.id)).collect();
        children.sort_by_key(|c| std::cmp::Reverse(latest(c)));
        for c in children {
            place(c, depth + 1, all, latest, placed, out);
        }
    }
    let mut roots: Vec<&SessionInfo> = sessions.iter().filter(|s| s.parent.as_ref().is_none_or(|p| !ids.contains(p))).collect();
    roots.sort_by_key(|s| std::cmp::Reverse(latest(s)));
    for r in roots {
        place(r, 0, &sessions, &latest, &mut placed, &mut out);
    }
    // Any left (a loop of parents): at the top.
    for s in &sessions {
        place(s, 0, &sessions, &latest, &mut placed, &mut out);
    }
    out
}

fn read_info(path: &Path) -> Option<(SessionInfo, Lineage)> {
    let modified = std::fs::metadata(path).ok()?.modified().ok()?.duration_since(UNIX_EPOCH).ok()?.as_secs();
    let id = path.file_stem()?.to_string_lossy().into_owned();
    let file = std::fs::File::open(path).ok()?;
    let mut first_prompt: Option<String> = None;
    let mut title: Option<String> = None;
    // A name given to it (Claude Code's /rename, or Shed's Rename), which
    // wins over the title Claude Code makes up; the last one counts.
    let mut custom: Option<String> = None;
    let mut branch = None;
    let mut prompts = 0;
    let mut lineage = Lineage::default();
    let mut messages = 0;
    for line in BufReader::new(file).lines().map_while(Result::ok) {
        // Messages (and only they) have ids: where each is, by prompt.
        if line.contains("\"uuid\"")
            && let Ok(rec) = serde_json::from_str::<Record>(&line)
            && let Some(uuid) = rec.uuid
        {
            if lineage.started.is_empty() {
                lineage.started = rec.timestamp.unwrap_or_default();
                lineage.first_parent = rec.parent;
            }
            lineage.ids.entry(uuid).or_insert((messages, prompts));
            messages += 1;
        }
        // Most lines are neither: look before parsing.
        let is_title = line.contains("\"ai-title\"") || line.contains("\"summary\"") || line.contains("\"custom-title\"");
        let is_user = line.contains("\"user\"") && !line.contains("\"tool_result\"");
        if !is_title && !is_user {
            continue;
        }
        let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
        match v.get("type").and_then(Value::as_str) {
            Some("ai-title") => title = v.get("aiTitle").and_then(Value::as_str).map(String::from),
            Some("custom-title") => custom = v.get("customTitle").and_then(Value::as_str).map(str::trim).filter(|t| !t.is_empty()).map(String::from),
            Some("summary") => title = title.or_else(|| v.get("summary").and_then(Value::as_str).map(String::from)),
            Some("user") if v.get("isSidechain").and_then(Value::as_bool) != Some(true) && v.get("isMeta").and_then(Value::as_bool) != Some(true) => {
                let text = match v.get("message").and_then(|m| m.get("content")) {
                    Some(Value::String(s)) => s.clone(),
                    Some(Value::Array(blocks)) => blocks.iter().filter_map(|b| b.get("text").and_then(Value::as_str)).collect::<Vec<_>>().join(" "),
                    _ => continue,
                };
                if text.is_empty() || text.starts_with('<') || text.starts_with("[Request interrupted") {
                    continue;
                }
                prompts += 1;
                if let Some(uuid) = v.get("uuid").and_then(Value::as_str) {
                    if let Some(e) = lineage.ids.get_mut(uuid) {
                        e.1 = prompts;
                    }
                    lineage.prompt_ids.push(uuid.to_string());
                }
                if first_prompt.is_none() {
                    first_prompt = Some(text);
                    branch = v.get("gitBranch").and_then(Value::as_str).filter(|b| !b.is_empty()).map(String::from);
                }
            }
            _ => {}
        }
    }
    let first = first_prompt?;
    if first.starts_with(SHED_PROMPT_PREAMBLE) {
        return None;
    }
    let title = custom.or(title).unwrap_or_else(|| {
        let line = first.lines().next().unwrap_or("").trim();
        let mut short: String = line.chars().take(80).collect();
        if line.chars().count() > 80 {
            short.push('…');
        }
        short
    });
    Some((SessionInfo { id, title, modified, branch, prompts, ..Default::default() }, lineage))
}

/// Names a session, as Claude Code's `/rename` does: a `custom-title`
/// record at its end, so Claude Code shows the name too. An empty name goes
/// back to the title Claude Code made up.
pub fn rename_session(folder: &Path, id: &str, name: &str) -> std::io::Result<()> {
    rename_session_in(&sessions_dir(folder), id, name)
}

fn rename_session_in(dir: &Path, id: &str, name: &str) -> std::io::Result<()> {
    use std::io::Write;
    let path = dir.join(format!("{id}.jsonl"));
    if !path.is_file() {
        return Err(std::io::Error::new(std::io::ErrorKind::NotFound, "no such session"));
    }
    let record = serde_json::json!({"type": "custom-title", "customTitle": name.trim(), "sessionId": id});
    // On a line of its own, even after a last line with no line break.
    let ends_clean = {
        use std::io::{Read, Seek, SeekFrom};
        let mut f = std::fs::File::open(&path)?;
        let len = f.metadata()?.len();
        let mut last = [0u8; 1];
        len == 0 || (f.seek(SeekFrom::End(-1)).is_ok() && f.read_exact(&mut last).is_ok() && last[0] == b'\n')
    };
    let mut file = std::fs::OpenOptions::new().append(true).open(path)?;
    file.write_all(format!("{}{record}\n", if ends_clean { "" } else { "\n" }).as_bytes())
}

/// The sessions that go on from `id`, as listed: continued or branched from
/// it, and on from those. They read their beginning from its file. Forks
/// made from it are not among them (they hold their beginning).
pub fn going_on_from(sessions: &[SessionInfo], id: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut stack = vec![id.to_string()];
    while let Some(at) = stack.pop() {
        // A fork made from one stands on its own: it stays.
        for s in sessions.iter().filter(|s| s.parent.as_deref() == Some(at.as_str()) && s.fork.is_none()) {
            if s.id != id && !out.contains(&s.id) {
                out.push(s.id.clone());
                stack.push(s.id.clone());
            }
        }
    }
    out
}

/// How many sessions were forked from those of `ids` (and stay when they go).
pub fn forks_of(sessions: &[SessionInfo], ids: &[String]) -> usize {
    sessions.iter().filter(|s| s.fork.as_ref().is_some_and(|f| ids.contains(&f.of)) && !ids.contains(&s.id)).count()
}

/// Whether `id` can be a session's id (Claude Code's are UUIDs): nothing
/// that could name a file elsewhere.
pub fn is_session_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 128 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// A session's files: `<id>.jsonl`, and its `<id>/` folder (its
/// sub-agents and the like) when it has one.
pub fn session_files(folder: &Path, id: &str) -> Vec<PathBuf> {
    session_files_in(&sessions_dir(folder), id)
}

fn session_files_in(dir: &Path, id: &str) -> Vec<PathBuf> {
    if !is_session_id(id) {
        return Vec::new();
    }
    [dir.join(format!("{id}.jsonl")), dir.join(id)].into_iter().filter(|p| p.exists()).collect()
}

/// Moves sessions' files out of Claude Code's way, into a new folder of
/// `trash` named `<unix seconds>-<first id>`, with a `restore.txt` saying
/// how to put each back. The folder made.
pub fn trash_sessions(folder: &Path, ids: &[String], trash: &Path) -> std::io::Result<PathBuf> {
    trash_sessions_in(&sessions_dir(folder), ids, trash)
}

fn trash_sessions_in(dir: &Path, ids: &[String], trash: &Path) -> std::io::Result<PathBuf> {
    use std::io::{Error, ErrorKind};
    let first = ids.first().ok_or_else(|| Error::new(ErrorKind::InvalidInput, "no session"))?;
    if let Some(bad) = ids.iter().find(|id| !is_session_id(id)) {
        return Err(Error::new(ErrorKind::InvalidInput, format!("not a session id: {bad:?}")));
    }
    if !dir.join(format!("{first}.jsonl")).is_file() {
        return Err(Error::new(ErrorKind::NotFound, "no such session"));
    }
    let now = std::time::SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    std::fs::create_dir_all(trash)?;
    let mut to = trash.join(format!("{now}-{first}"));
    let mut n = 1;
    while to.exists() {
        n += 1;
        to = trash.join(format!("{now}-{first}-{n}"));
    }
    std::fs::create_dir(&to)?;
    let quote = |p: &Path| format!("'{}'", p.to_string_lossy().replace('\'', r"'\''"));
    let mut restore = String::from(
        "Claude Code sessions deleted in Shed. To restore them, move their files back\n\
         where they were (with Claude Code not running in that folder):\n\n",
    );
    for id in ids {
        for from in session_files_in(dir, id) {
            let Some(name) = from.file_name() else { continue };
            let kept = to.join(name);
            move_path(&from, &kept)?;
            restore.push_str(&format!("mv {} {}\n", quote(&kept), quote(&from)));
        }
    }
    std::fs::write(to.join("restore.txt"), restore)?;
    Ok(to)
}

/// Renames, or (onto another file system) copies, then deletes.
fn move_path(from: &Path, to: &Path) -> std::io::Result<()> {
    if std::fs::rename(from, to).is_ok() {
        return Ok(());
    }
    fn copy(from: &Path, to: &Path) -> std::io::Result<()> {
        if from.is_dir() {
            std::fs::create_dir_all(to)?;
            for e in std::fs::read_dir(from)? {
                let e = e?;
                copy(&e.path(), &to.join(e.file_name()))?;
            }
            Ok(())
        } else {
            std::fs::copy(from, to).map(|_| ())
        }
    }
    copy(from, to)?;
    if from.is_dir() { std::fs::remove_dir_all(from) } else { std::fs::remove_file(from) }
}

/// Deletes what `trash_sessions` put in `trash` more than `max_age` ago (by
/// the time its folder is named with); how many went.
pub fn prune_trash(trash: &Path, max_age: std::time::Duration) -> usize {
    let Some(cutoff) = std::time::SystemTime::now().checked_sub(max_age).and_then(|t| t.duration_since(UNIX_EPOCH).ok()) else { return 0 };
    let Ok(entries) = std::fs::read_dir(trash) else { return 0 };
    let mut gone = 0;
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let Some(Ok(when)) = name.split('-').next().map(str::parse::<u64>) else { continue };
        if when < cutoff.as_secs() && e.path().is_dir() && std::fs::remove_dir_all(e.path()).is_ok() {
            gone += 1;
        }
    }
    gone
}

/// A saved session as a conversation; its prompts' pictures are kept in
/// `picture_dir`, to show them.
pub fn load_session(folder: &Path, id: &str, picture_dir: Option<std::path::PathBuf>) -> Option<Transcript> {
    load_from(&sessions_dir(folder), folder, id, picture_dir)
}

fn load_from(dir: &Path, folder: &Path, id: &str, picture_dir: Option<std::path::PathBuf>) -> Option<Transcript> {
    if !dir.join(format!("{id}.jsonl")).is_file() {
        return None;
    }
    let mut t = Transcript::new(&folder.to_string_lossy());
    t.picture_dir = picture_dir;
    // The sessions it goes on from first, each up to where it does; a
    // message copied from one file to the next is read once.
    let mut seen = std::collections::HashSet::new();
    for (part, cut) in conversation(dir, id) {
        let Ok(file) = std::fs::File::open(dir.join(format!("{part}.jsonl"))) else { continue };
        t.reading_session = Some(part.clone());
        // Messages counted as `read_info` counts them, so `cut` points the same.
        let mut at = 0;
        for line in BufReader::new(file).lines().map_while(Result::ok) {
            if line.contains("\"uuid\"")
                && let Ok(rec) = serde_json::from_str::<Record>(&line)
                && let Some(uuid) = rec.uuid
            {
                if cut.is_some_and(|c| at > c) {
                    break;
                }
                at += 1;
                if !seen.insert(uuid) {
                    continue;
                }
            }
            // Messages, and what came while Claude worked (notifications).
            if !(line.contains("\"user\"") || line.contains("\"assistant\"") || line.contains("\"queued_command\"")) {
                continue;
            }
            if let Ok(v) = serde_json::from_str::<Value>(&line) {
                t.apply(&v);
            }
        }
        // Its sub-agents, as steps of their Agent tools.
        t.read_subagents(&dir.join(&part).join("subagents"));
    }
    t.reading_session = None;
    t.status.session = Some(id.to_string());
    t.status.state = crate::State::Idle;
    t.status.since = None;
    t.finish_loading();
    Some(t)
}

/// The session files a conversation is read from, oldest first: each with
/// the place of its last message that belongs (`None`: all, the last one).
fn conversation(dir: &Path, id: &str) -> Vec<(String, Option<usize>)> {
    let found: Vec<(SessionInfo, Lineage)> = std::fs::read_dir(dir)
        .map(|d| d.filter_map(Result::ok).filter(|e| e.path().extension().is_some_and(|x| x == "jsonl")).filter_map(|e| read_info(&e.path())).collect())
        .unwrap_or_default();
    // A fork Shed made is read from its own file only (the original's
    // copy): its prompts are its own, to edit as its own.
    let parents = parents(&found, &read_origins(dir));
    let Some(mut at) = found.iter().position(|(s, _)| s.id == id) else { return vec![(id.to_string(), None)] };
    let mut chain = vec![(id.to_string(), None)];
    while let Some(p) = &parents[at]
        && chain.len() < 64
    {
        chain.push((found[p.parent].0.id.clone(), Some(p.cut)));
        at = p.parent;
    }
    chain.reverse();
    chain
}


#[cfg(test)]
mod tests {
    use super::*;

    /// A session file of prompts and answers: (id, parent) per message,
    /// prompts where the text is given.
    fn write_session(dir: &Path, id: &str, started: &str, messages: &[(&str, Option<&str>, Option<&str>)]) -> PathBuf {
        let mut lines = vec![format!(r#"{{"type":"ai-title","aiTitle":"Apartments","sessionId":"{id}"}}"#)];
        for (uuid, parent, prompt) in messages {
            let parent = parent.map_or("null".to_string(), |p| format!("\"{p}\""));
            lines.push(match prompt {
                Some(text) => format!(r#"{{"type":"user","uuid":"{uuid}","parentUuid":{parent},"timestamp":"{started}","sessionId":"{id}","message":{{"role":"user","content":"{text}"}}}}"#),
                None => format!(r#"{{"type":"assistant","uuid":"{uuid}","parentUuid":{parent},"timestamp":"{started}","sessionId":"{id}","message":{{"role":"assistant","content":[{{"type":"text","text":"ok"}}]}}}}"#),
            });
        }
        let path = dir.join(format!("{id}.jsonl"));
        std::fs::write(&path, lines.join("\n")).unwrap();
        path
    }

    #[test]
    fn sessions_list_under_the_one_they_came_from() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        // The first: three prompts.
        write_session(d, "a", "2026-11-13T08:00:00Z", &[("p1", None, Some("one")), ("r1", Some("p1"), None), ("p2", Some("r1"), Some("two")), ("r2", Some("p2"), None), ("p3", Some("r2"), Some("three")), ("r3", Some("p3"), None)]);
        // Continued from it (a new file going on after its last answer).
        write_session(d, "b", "2026-11-13T12:00:00Z", &[("p4", Some("r3"), Some("four")), ("r4", Some("p4"), None)]);
        // Branched: the first prompt kept, the second edited.
        write_session(d, "c", "2026-11-13T10:00:00Z", &[("p1", None, Some("one")), ("r1", Some("p1"), None), ("q2", Some("r1"), Some("two, changed")), ("s2", Some("q2"), None)]);
        // Unrelated.
        write_session(d, "z", "2026-11-12T08:00:00Z", &[("x1", None, Some("else"))]);
        let found: Vec<_> = ["a", "b", "c", "z"].iter().filter_map(|id| read_info(&d.join(format!("{id}.jsonl")))).collect();
        let linked = link(found, &Origins::default());
        let get = |id: &str| linked.iter().find(|s| s.id == id).unwrap().clone();
        assert_eq!((get("b").parent.as_deref(), get("b").from, get("b").branched), (Some("a"), 3, false));
        assert_eq!((get("c").parent.as_deref(), get("c").from, get("c").branched), (Some("a"), 1, true));
        // A continuation that copies the parent's prompts, then goes on.
        write_session(d, "e", "2026-11-13T13:00:00Z", &[("p2", Some("r1"), Some("two")), ("r2", Some("p2"), None), ("p3", Some("r2"), Some("three")), ("r3", Some("p3"), None), ("p9", Some("r3"), Some("nine"))]);
        let again = link(["a", "e"].iter().filter_map(|id| read_info(&d.join(format!("{id}.jsonl")))).collect(), &Origins::default());
        let e = again.iter().find(|s| s.id == "e").unwrap();
        assert_eq!((e.parent.as_deref(), e.from, e.branched), (Some("a"), 3, false), "copied, then went on from the end");
        assert_eq!(get("a").parent, None);
        assert_eq!(get("z").parent, None);
        assert_eq!((get("b").whole, get("c").whole), (4, 2), "a conversation's prompts, once each");
        // Read as one conversation: a's prompts, then b's, once each.
        let t = load_from(d, Path::new("/tmp"), "b", None).unwrap();
        let prompts: Vec<String> = t.entries.iter().filter_map(|e| if let crate::Entry::User { text, .. } = e { Some(text.clone()) } else { None }).collect();
        assert_eq!(prompts, ["one", "two", "three", "four"]);
        // Editing "four" goes back to a message of the first file: resumed from it.
        let mark = t.prompts.iter().find(|m| m.uuid.as_deref() == Some("p4")).unwrap();
        assert_eq!((mark.before.as_deref(), mark.session.as_deref()), (Some("r3"), Some("a")));
        // A branch reads its own path only.
        let t = load_from(d, Path::new("/tmp"), "c", None).unwrap();
        let prompts: Vec<String> = t.entries.iter().filter_map(|e| if let crate::Entry::User { text, .. } = e { Some(text.clone()) } else { None }).collect();
        assert_eq!(prompts, ["one", "two, changed"]);
        // Renamed (as Claude Code's /rename does): the name wins, the last one
        // counts, and an empty one gives the made-up title back.
        let named = |name: &str| {
            rename_session_in(d, "a", name).unwrap();
            read_info(&d.join("a.jsonl")).unwrap().0.title
        };
        assert_eq!(named("Board rework"), "Board rework");
        assert_eq!(named("Board rework, part 2"), "Board rework, part 2");
        assert_eq!(named(""), "Apartments");
        let tree = as_tree(linked);
        let order: Vec<(String, usize)> = tree.iter().map(|s| (s.id.clone(), s.depth)).collect();
        assert_eq!(order.len(), 4);
        assert_eq!(order[0].1, 0);
        let a = order.iter().position(|(id, _)| id == "a").unwrap();
        assert!(order[a + 1].1 == 1 && order[a + 2].1 == 1, "{order:?}");
    }

    #[test]
    fn a_deleted_session_goes_to_the_trash_with_those_going_on_from_it() {
        let dir = tempfile::tempdir().unwrap();
        let d = &dir.path().join("sessions");
        std::fs::create_dir_all(d).unwrap();
        write_session(d, "a", "2026-11-13T08:00:00Z", &[("p1", None, Some("one")), ("r1", Some("p1"), None), ("p2", Some("r1"), Some("two")), ("r2", Some("p2"), None)]);
        // Continued from a, and on from that; branched from a; unrelated.
        write_session(d, "b", "2026-11-13T12:00:00Z", &[("p4", Some("r2"), Some("four")), ("r4", Some("p4"), None)]);
        write_session(d, "bb", "2026-11-13T14:00:00Z", &[("p5", Some("r4"), Some("five")), ("r5", Some("p5"), None)]);
        write_session(d, "c", "2026-11-13T10:00:00Z", &[("p1", None, Some("one")), ("r1", Some("p1"), None), ("q2", Some("r1"), Some("two, changed"))]);
        write_session(d, "z", "2026-11-12T08:00:00Z", &[("x1", None, Some("else"))]);
        std::fs::create_dir_all(d.join("a/subagents")).unwrap();
        std::fs::write(d.join("a/subagents/agent-1.jsonl"), "{}\n").unwrap();
        let found: Vec<_> = ["a", "b", "bb", "c", "z"].iter().filter_map(|id| read_info(&d.join(format!("{id}.jsonl")))).collect();
        let listed = as_tree(link(found, &Origins::default()));
        let mut later = going_on_from(&listed, "a");
        later.sort();
        assert_eq!(later, ["b", "bb", "c"]);
        assert_eq!(going_on_from(&listed, "b"), ["bb"]);
        assert!(going_on_from(&listed, "z").is_empty());
        assert_eq!(session_files_in(d, "a"), [d.join("a.jsonl"), d.join("a")]);
        assert!(session_files_in(d, "../a").is_empty(), "nothing outside the sessions folder");

        let trash = dir.path().join("trash");
        let ids: Vec<String> = ["b", "bb"].iter().map(|s| s.to_string()).collect();
        let kept = trash_sessions_in(d, &ids, &trash).unwrap();
        assert!(kept.starts_with(&trash) && kept.file_name().unwrap().to_string_lossy().ends_with("-b"), "{kept:?}");
        assert!(kept.join("b.jsonl").is_file() && kept.join("bb.jsonl").is_file());
        assert!(!d.join("b.jsonl").exists() && !d.join("bb.jsonl").exists());
        let restore = std::fs::read_to_string(kept.join("restore.txt")).unwrap();
        assert!(restore.contains(&format!("mv '{}' '{}'", kept.join("bb.jsonl").display(), d.join("bb.jsonl").display())), "{restore}");
        // With its folder (sub-agents) too.
        let kept = trash_sessions_in(d, &["a".to_string(), "c".to_string()], &trash).unwrap();
        assert!(kept.join("a/subagents/agent-1.jsonl").is_file() && kept.join("c.jsonl").is_file());
        assert!(!d.join("a").exists() && !d.join("a.jsonl").exists());
        assert!(d.join("z.jsonl").is_file(), "the others stay");
        assert!(trash_sessions_in(d, &["a".to_string()], &trash).is_err(), "gone already");
        assert!(trash_sessions_in(d, &["../z".to_string()], &trash).is_err());

        // Kept 30 days: an older one goes, the new ones stay.
        std::fs::create_dir_all(trash.join("1000-old/x")).unwrap();
        std::fs::write(trash.join("1000-old/x/y.jsonl"), "").unwrap();
        assert_eq!(prune_trash(&trash, std::time::Duration::from_secs(30 * 24 * 3600)), 1);
        assert!(!trash.join("1000-old").exists());
        assert_eq!(std::fs::read_dir(&trash).unwrap().count(), 2);
    }

    /// Forks Shed made (noted in `ORIGINS_FILE`) are conversations of their
    /// own; continuations and edited messages stay with theirs.
    #[test]
    fn forks_shed_made_stand_on_their_own() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        let a_msgs = [("p1", None, Some("one")), ("r1", Some("p1"), None), ("p2", Some("r1"), Some("two")), ("r2", Some("p2"), None), ("p3", Some("r2"), Some("three")), ("r3", Some("p3"), None)];
        write_session(d, "a", "2026-11-13T08:00:00Z", &a_msgs);
        // Claude Code's fork: a copy of the whole session, going on. From its end...
        let mut f_msgs = a_msgs.to_vec();
        f_msgs.extend([("p4", Some("r3"), Some("four")), ("r4", Some("p4"), None)]);
        write_session(d, "f", "2026-11-13T12:00:00Z", &f_msgs);
        // ... and from its middle (the original went on after it was forked).
        let mut g_msgs = a_msgs[..4].to_vec();
        g_msgs.extend([("g3", Some("r2"), Some("three, elsewhere")), ("h3", Some("g3"), None)]);
        write_session(d, "g", "2026-11-13T12:30:00Z", &g_msgs);
        // An earlier message of `a` edited: a branch of it.
        write_session(d, "c", "2026-11-13T10:00:00Z", &[("p1", None, Some("one")), ("r1", Some("p1"), None), ("q2", Some("r1"), Some("two, changed")), ("s2", Some("q2"), None)]);
        // `f` continued in a new file, and an earlier message of `f` edited
        // (Shed noted it came from `f`, though `a` has that message too).
        write_session(d, "fc", "2026-11-13T14:00:00Z", &[("p5", Some("r4"), Some("five")), ("r5", Some("p5"), None)]);
        write_session(d, "fe", "2026-11-13T15:00:00Z", &[("p1", None, Some("one")), ("r1", Some("p1"), None), ("e2", Some("r1"), Some("two, from f")), ("t2", Some("e2"), None)]);
        // Noted a fork, but going on from a message of another file: it
        // cannot stand on its own, so it stays under it.
        write_session(d, "x", "2026-11-13T16:00:00Z", &[("x4", Some("r3"), Some("four, again")), ("y4", Some("x4"), None)]);

        // Before Shed notes anything, the forks are parts of `a`.
        let listed = list_in(d);
        let get = |l: &[SessionInfo], id: &str| l.iter().find(|s| s.id == id).unwrap().clone();
        assert_eq!((get(&listed, "f").parent.as_deref(), get(&listed, "f").branched), (Some("a"), false));
        assert_eq!((get(&listed, "g").parent.as_deref(), get(&listed, "g").branched), (Some("a"), true));

        note_origin_in(d, "f", "a", true).unwrap();
        note_origin_in(d, "g", "a", true).unwrap();
        note_origin_in(d, "x", "a", true).unwrap();
        note_origin_in(d, "fe", "f", false).unwrap();
        assert!(note_origin_in(d, "../f", "a", true).is_err() && note_origin_in(d, "a", "a", true).is_err());
        // Read back from the file, as every process listing sessions does.
        let listed = list_in(d);
        let (f, g) = (get(&listed, "f"), get(&listed, "g"));
        assert_eq!((f.parent, f.depth, f.fork.clone()), (None, 0, Some(ForkOf { of: "a".into(), title: "Apartments".into(), after: Some(3) })));
        assert_eq!((g.parent, g.depth, g.fork.as_ref().and_then(|f| f.after)), (None, 0, Some(2)));
        assert_eq!((f.whole, g.whole), (4, 3), "a fork's prompts are its own");
        assert_eq!(f.fork.as_ref().unwrap().label(), "⑂ fork of “Apartments” · after #3");
        // What goes on from a fork is under it; the rest stays as it was.
        assert_eq!((get(&listed, "fc").parent.as_deref(), get(&listed, "fc").branched, get(&listed, "fc").whole), (Some("f"), false, 5));
        assert_eq!((get(&listed, "fe").parent.as_deref(), get(&listed, "fe").branched), (Some("f"), true));
        assert_eq!((get(&listed, "c").parent.as_deref(), get(&listed, "c").branched), (Some("a"), true));
        assert_eq!((get(&listed, "x").parent.as_deref(), get(&listed, "x").fork.clone()), (Some("a"), None));
        // Claude Code keeps the copied messages' times: an edited copy that
        // starts as its original does is found by what Shed noted.
        write_session(d, "same", "2026-11-13T08:00:00Z", &[("p1", None, Some("one")), ("r1", Some("p1"), None), ("w2", Some("r1"), Some("two, once more"))]);
        assert_eq!(get(&list_in(d), "same").parent, None);
        note_origin_in(d, "same", "a", false).unwrap();
        let listed = list_in(d);
        assert_eq!((get(&listed, "same").parent.as_deref(), get(&listed, "same").from), (Some("a"), 1));
        std::fs::remove_file(d.join("same.jsonl")).unwrap();
        let listed = list_in(d);
        let rows = crate::session_rows(&listed, Vec::new(), &Default::default(), "");
        let roots: Vec<(String, usize, bool)> = rows
            .iter()
            .filter_map(|r| match r {
                crate::SessionRow::Conversation { root, parts, fork, .. } => Some((root.clone(), *parts, fork.is_some())),
                _ => None,
            })
            .collect();
        let mut sorted = roots.clone();
        sorted.sort();
        assert_eq!(sorted, [("a".into(), 3, false), ("f".into(), 3, true), ("g".into(), 1, true)], "{roots:?}");

        // Deleting `a` takes its continuations and branches, not its forks.
        let mut later = going_on_from(&listed, "a");
        later.sort();
        assert_eq!(later, ["c", "x"]);
        assert_eq!(going_on_from(&listed, "f").len(), 2);
        assert_eq!(forks_of(&listed, &["a".to_string(), "c".to_string(), "x".to_string()]), 2);
        // A fork reads from its own file: all of it, its prompts its own.
        assert_eq!(conversation(d, "f"), [("f".to_string(), None)]);
        let prompts = |id: &str| -> Vec<String> {
            let t = load_from(d, Path::new("/tmp"), id, None).unwrap();
            t.entries.iter().filter_map(|e| if let crate::Entry::User { text, .. } = e { Some(text.clone()) } else { None }).collect()
        };
        assert_eq!(prompts("f"), ["one", "two", "three", "four"]);
        let mut gone = vec!["a".to_string()];
        gone.extend(later);
        keep_fork_marks_in(d, &listed, &gone).unwrap();
        trash_sessions_in(d, &gone, &dir.path().join("trash")).unwrap();
        // Gone, the original is still named, and the forks read whole.
        let listed = list_in(d);
        assert_eq!(get(&listed, "f").fork, Some(ForkOf { of: "a".into(), title: "Apartments".into(), after: Some(3) }));
        assert_eq!(get(&listed, "g").fork.and_then(|f| f.after), Some(2));
        assert_eq!(prompts("f"), ["one", "two", "three", "four"]);
        assert_eq!(prompts("fc"), ["one", "two", "three", "four", "five"]);
        // A notes file Shed cannot read is no notes.
        std::fs::write(d.join(ORIGINS_FILE), "{ not json").unwrap();
        assert!(list_in(d).iter().all(|s| s.fork.is_none()));
    }

    fn fixture(name: &str) -> PathBuf {
        PathBuf::from(format!("{}/tests/sessions/{name}", env!("CARGO_MANIFEST_DIR")))
    }

    /// Recorded: a background command, a sub-agent and one in the
    /// background; the agents' own records are in `<session>/subagents/`.
    #[test]
    fn a_saved_session_shows_its_agents_and_notifications() {
        use crate::{Entry, RunState};
        let t = load_from(&fixture("agents"), Path::new("/tmp/shed-cap-b"), "54996e21-70cb-43f1-88b0-3e377cd622bd", None).unwrap();
        let users: Vec<&str> = t.entries.iter().filter_map(|e| if let Entry::User { text, .. } = e { Some(text.as_str()) } else { None }).collect();
        assert_eq!(users.len(), 1, "the prompt only, no notification or sub-agent prompt: {users:#?}");
        assert!(users[0].starts_with("This is a test of tools"));
        let run = |name: &str| {
            t.entries
                .iter()
                .find_map(|e| match e {
                    Entry::Tool(x) if x.summary == name => x.run.as_deref().cloned(),
                    _ => None,
                })
                .unwrap()
        };
        let count = run("Agent: Count files");
        assert_eq!((count.state, count.background), (RunState::Done, false));
        assert!(count.steps.iter().any(|e| matches!(e, Entry::Tool(x) if x.summary == "$ ls -a" && x.result.is_some())), "{:#?}", count.steps);
        assert!(count.ended > count.started && count.started > 0);
        assert_eq!(count.tools, 1, "counted once, from its result or its steps");
        let echo = run("Agent: Echo twice");
        assert_eq!((echo.state, echo.background, echo.task.as_str()), (RunState::Done, true, "a49d0ab7a82dc4dff"));
        let steps: Vec<&str> = echo.steps.iter().filter_map(|e| if let Entry::Tool(x) = e { Some(x.summary.as_str()) } else { None }).collect();
        assert_eq!(steps, ["$ echo one", "$ echo two"]);
        assert_eq!(run("$ sleep 4").state, RunState::Done);
        let notes: Vec<&str> = t.entries.iter().filter_map(|e| if let Entry::Note(n) = e { Some(n.text.as_str()) } else { None }).collect();
        assert_eq!(notes, ["Background command \"Sleep 4 seconds in background\" completed (exit code 0)", "Agent \"Echo twice\" finished"]);
        assert!(t.status.timers.is_empty());
    }

    /// Agents that hand their reports back as messages (shapes from real
    /// sessions, the words made up): one while Claude works, one while it is
    /// idle. Each report is a folded note named after its agent, once; the
    /// notifications that only point at it carry nothing more; nothing is
    /// the user's but the prompt.
    #[test]
    fn hand_backs_are_reports_not_prompts() {
        use crate::{Entry, NoteKind};
        let t = load_from(&fixture("handback"), Path::new("/tmp/shed-handback"), "7e0c3b1a-5d2f-4c8e-9a61-2b4f8d0e1c55", None).unwrap();
        let users = t.entries.iter().filter(|e| matches!(e, Entry::User { .. })).count();
        assert_eq!(users, 1, "{:#?}", t.entries);
        let notes: Vec<(NoteKind, &str, &str)> = t.entries.iter().filter_map(|e| if let Entry::Note(n) = e { Some((n.kind, n.text.as_str(), n.detail.as_str())) } else { None }).collect();
        assert_eq!(
            notes,
            [
                (NoteKind::Message, "Agent report from “Sort lists”: Both lists are sorted.", "Both lists are sorted.\n- `a.txt`: 3 lines\n- `b.txt`: 5 lines"),
                (NoteKind::Task, "Agent \"Sort lists\" finished", ""),
                (NoteKind::Message, "Agent report from “Count words”: Word count done", "## Word count done\n\nThe file has **42** words.\n\n```sh\nwc -w notes.txt\n```"),
                (NoteKind::Task, "Agent \"Count words\" finished", ""),
            ]
        );
        let reports: Vec<String> = t.entries.iter().filter_map(|e| if let Entry::Tool(x) = e { x.run.as_ref().map(|r| r.report.clone()) } else { None }).collect();
        assert!(reports[0].starts_with("## Word count done") && reports[1].starts_with("Both lists"), "{reports:#?}");
    }

    /// Recorded: a wake-up, a job, a watch and its events, as the session
    /// file keeps them; read back, nothing is left waiting.
    #[test]
    fn a_saved_session_shows_its_wake_ups_and_watches() {
        use crate::Entry;
        let t = load_from(&fixture("timers"), Path::new("/tmp/shed-cap-c"), "fa1e436c-2ca9-4680-aad8-ea160a2b764c", None).unwrap();
        let users = t.entries.iter().filter(|e| matches!(e, Entry::User { .. })).count();
        assert_eq!(users, 1, "{:#?}", t.entries);
        let notes: Vec<&str> = t.entries.iter().filter_map(|e| if let Entry::Note(n) = e { Some(n.text.as_str()) } else { None }).collect();
        assert_eq!(
            notes,
            [
                "Monitor event: \"three events\": ev1",
                "Monitor event: \"three events\": ev2",
                "Monitor event: \"three events\": ev3",
                "Monitor \"three events\" stream ended",
                "Scheduled job ran: Say tick, then delete this cron job with CronDelete.",
                "Woke up: check back on the test",
            ]
        );
        assert!(t.status.timers.is_empty(), "no Claude Code runs it now: {:?}", t.status.timers);
    }

    #[test]
    fn folders_name_their_sessions_dir() {
        let dir = sessions_dir(Path::new("/home/you/Workspace/my.app"));
        assert!(dir.ends_with("projects/-home-you-Workspace-my-app"), "{dir:?}");
    }

    #[test]
    fn sessions_list_with_titles_and_hide_shed_prompts() {
        let home = tempfile::tempdir().unwrap();
        // SAFETY: tests in this module set it to the same value before reading it.
        unsafe { std::env::set_var("CLAUDE_CONFIG_DIR", home.path()) };
        let folder = Path::new("/tmp/shed-ai-test");
        let dir = sessions_dir(folder);
        std::fs::create_dir_all(&dir).unwrap();
        let fixture = std::fs::read_to_string(format!("{}/tests/streams/session.jsonl", env!("CARGO_MANIFEST_DIR"))).unwrap();
        std::fs::write(dir.join("aaa.jsonl"), &fixture).unwrap();
        let shed = format!(
            "{{\"type\":\"user\",\"message\":{{\"role\":\"user\",\"content\":\"{SHED_PROMPT_PREAMBLE}. Shell: bash\"}}}}\n"
        );
        std::fs::write(dir.join("bbb.jsonl"), shed).unwrap();
        let list = list_sessions(folder);
        assert_eq!(list.len(), 1, "{list:?}");
        assert_eq!((list[0].id.as_str(), list[0].title.as_str(), list[0].prompts), ("aaa", "Notes.txt line append", 1));
        let t = load_session(folder, "aaa", None).unwrap();
        assert!(!t.entries.is_empty());
    }
}

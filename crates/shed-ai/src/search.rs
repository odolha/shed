//! Searching the text of a folder's conversations: the user's prompts and
//! Claude's answers (code blocks included), read straight from Claude Code's
//! session files, line by line. Tool calls, their output, thinking and
//! Claude Code's own notes are left out: they are mostly noise (a file read
//! holds every word of the file) and are folded in the conversation.
//!
//! Conversations come as the sessions list groups them (the files that go
//! on from one another, once), newest first; a message copied from one file
//! into the next is found once, in the file read first (the conversation's
//! oldest), which is the file a hit opens. It stops at limits (hits per
//! conversation, conversations, time) and when told to.

use std::collections::HashSet;
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use serde_json::Value;
use shed_model::MessageRole;

use crate::SessionInfo;
use crate::sessions::sessions_dir;

/// The longest query taken (in characters).
pub const MAX_QUERY: usize = 200;

/// Where a search stops.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// Snippets per conversation (more matches set `Found::more`).
    pub per_conversation: usize,
    /// Conversations found, at most.
    pub conversations: usize,
    /// How long it reads at most.
    pub time: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Limits { per_conversation: 3, conversations: 50, time: Duration::from_secs(10) }
    }
}

/// A match in a message, as a snippet of its text.
#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    /// The session file the message is in: the one to open.
    pub session: String,
    pub role: MessageRole,
    /// Claude Code's id for the message (empty when not known).
    pub uuid: String,
    /// When, Unix seconds (0: not known).
    pub at: u64,
    /// The text around the match, on one line (line breaks as spaces),
    /// with `…` where it was cut.
    pub text: String,
    /// The matches in `text`, as byte ranges.
    pub ranges: Vec<(usize, usize)>,
    /// Which match of the message's the first range is (from 0), counted
    /// over the message's whole text.
    pub nth: usize,
    /// The message's beginning (`shed_model::bookmarks::excerpt`), to find
    /// it in the conversation as shown when its id is not known there.
    pub excerpt: String,
}

/// A conversation with matches.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    /// Its first file (as the sessions list's `root`).
    pub root: String,
    /// Its most recent file (the list's `tip`): its title and time.
    pub tip: String,
    pub title: String,
    pub modified: u64,
    /// How many files it has.
    pub parts: usize,
    pub hits: Vec<Hit>,
    /// It has more matches than `hits` show.
    pub more: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Searched {
    pub found: Vec<Found>,
    /// Every conversation was read (not stopped at a limit, the time or by
    /// being told to).
    pub complete: bool,
    /// Conversations read, of how many.
    pub read: usize,
    pub total: usize,
}

/// Searches the conversations of `folder` (`sessions` as `list_sessions`
/// gives them) for `query`, case aside, leaving out the session files in
/// `hidden` (private tabs'). Empty for an empty query.
pub fn search(folder: &Path, sessions: &[SessionInfo], hidden: &HashSet<String>, query: &str, limits: Limits, stop: &AtomicBool) -> Searched {
    search_in(&sessions_dir(folder), sessions, hidden, query, limits, stop)
}

pub(crate) fn search_in(dir: &Path, sessions: &[SessionInfo], hidden: &HashSet<String>, query: &str, limits: Limits, stop: &AtomicBool) -> Searched {
    let mut families = families(sessions);
    for f in &mut families {
        f.retain(|s| !hidden.contains(&s.id));
    }
    families.retain(|f| !f.is_empty());
    let mut out = Searched { total: families.len(), ..Default::default() };
    let query: String = query.trim().chars().take(MAX_QUERY).collect();
    let Some(matcher) = Matcher::new(&query) else {
        out.complete = true;
        return out;
    };
    let deadline = Instant::now() + limits.time;
    out.complete = true;
    for family in families {
        if out.found.len() >= limits.conversations.max(1) || stop.load(Ordering::Relaxed) || Instant::now() > deadline {
            out.complete = false;
            break;
        }
        let mut seen = HashSet::new();
        let mut hits = Vec::new();
        let mut more = false;
        let mut cut_short = false;
        'files: for s in &family {
            let Ok(file) = std::fs::File::open(dir.join(format!("{}.jsonl", s.id))) else { continue };
            for (n, line) in BufReader::new(file).lines().map_while(Result::ok).enumerate() {
                if n % 512 == 0 && (stop.load(Ordering::Relaxed) || Instant::now() > deadline) {
                    cut_short = true;
                    break 'files;
                }
                // Most lines hold no match: looked at before parsing.
                if !matcher.maybe_in(&line) {
                    continue;
                }
                let Some(message) = message_of(&line) else { continue };
                if !message.uuid.is_empty() && !seen.insert(message.uuid.clone()) {
                    continue;
                }
                let found = matcher.find(&message.text);
                if found.is_empty() {
                    continue;
                }
                // A snippet per match, those close by in the same one.
                let mut i = 0;
                while i < found.len() {
                    if hits.len() >= limits.per_conversation.max(1) {
                        more = true;
                        break 'files;
                    }
                    let (text, ranges, used) = snippet(&message.text, &found[i..]);
                    hits.push(Hit {
                        session: s.id.clone(),
                        role: message.role,
                        uuid: message.uuid.clone(),
                        at: message.at,
                        text,
                        ranges,
                        nth: i,
                        excerpt: shed_model::bookmarks::excerpt(&message.text),
                    });
                    i += used;
                }
            }
        }
        if cut_short {
            out.complete = false;
        }
        if !hits.is_empty() {
            let root = family[0];
            let tip = family.iter().max_by_key(|s| s.modified).copied().unwrap_or(root);
            out.found.push(Found { root: root.id.clone(), tip: tip.id.clone(), title: tip.title.clone(), modified: tip.modified, parts: family.len(), hits, more });
        }
        if cut_short {
            break;
        }
        out.read += 1;
    }
    out
}

/// The conversations of a list (`list_sessions`' order: each family's
/// first file at depth 0, the files going on from it after it).
fn families(sessions: &[SessionInfo]) -> Vec<Vec<&SessionInfo>> {
    let mut out: Vec<Vec<&SessionInfo>> = Vec::new();
    for s in sessions {
        match out.last_mut() {
            Some(f) if s.depth > 0 => f.push(s),
            _ => out.push(vec![s]),
        }
    }
    out
}

/// A prompt or an answer, as read from a line of a session file.
struct Message {
    role: MessageRole,
    uuid: String,
    at: u64,
    text: String,
}

/// The user's words or Claude's text in a line, as the conversation shows
/// them; `None` for anything else (tool calls and results, thinking,
/// sub-agents' messages, Claude Code's notes and context).
fn message_of(line: &str) -> Option<Message> {
    let v: Value = serde_json::from_str(line).ok()?;
    let flag = |k: &str| v.get(k).and_then(Value::as_bool) == Some(true);
    if flag("isSidechain") || flag("isMeta") || flag("isCompactSummary") {
        return None;
    }
    if v.get("origin").and_then(|o| o.get("kind")).and_then(Value::as_str) == Some("peer") {
        return None;
    }
    let content = v.get("message")?.get("content")?;
    let (role, text) = match v.get("type").and_then(Value::as_str)? {
        "user" => {
            let raw = match content {
                Value::String(s) => s.clone(),
                Value::Array(blocks) => blocks.iter().filter(|b| b.get("type").and_then(Value::as_str) == Some("text")).filter_map(|b| b.get("text").and_then(Value::as_str)).collect::<Vec<_>>().join(""),
                _ => return None,
            };
            let read = crate::notes::read_user_text(&raw);
            // As the conversation shows it: a slash command, and the words after it.
            let words = match read.command {
                Some(c) if !read.prompt.is_empty() => format!("{c}\n\n{}", read.prompt),
                Some(c) => c,
                None => read.prompt,
            };
            if words.starts_with(crate::sessions::SHED_PROMPT_PREAMBLE) {
                return None;
            }
            (MessageRole::User, words)
        }
        "assistant" => {
            let text = content.as_array()?.iter().filter(|b| b.get("type").and_then(Value::as_str) == Some("text")).filter_map(|b| b.get("text").and_then(Value::as_str)).collect::<Vec<_>>().join("\n\n");
            (MessageRole::Assistant, text)
        }
        _ => return None,
    };
    if text.trim().is_empty() {
        return None;
    }
    Some(Message {
        role,
        uuid: v.get("uuid").and_then(Value::as_str).unwrap_or("").to_string(),
        at: v.get("timestamp").and_then(Value::as_str).and_then(crate::transcript::parse_timestamp).unwrap_or(0),
        text,
    })
}

/// Finds a query in text, case aside.
pub struct Matcher {
    folded: String,
    /// The query as it may stand in a line of JSON, when that is the same
    /// text (no quotes, backslashes or control characters): lines without
    /// it are skipped unparsed.
    raw: Option<Vec<u8>>,
}

impl Matcher {
    /// `None` for an empty query.
    pub fn new(query: &str) -> Option<Matcher> {
        if query.is_empty() {
            return None;
        }
        let folded = fold(query).0;
        // JSON escapes only these (Claude Code writes the rest as it is).
        let plain = query.chars().all(|c| c != '"' && c != '\\' && !c.is_control());
        Some(Matcher { raw: plain.then(|| folded.as_bytes().to_vec()), folded })
    }

    /// Whether a line of JSON may hold the query (false: it does not).
    fn maybe_in(&self, line: &str) -> bool {
        match &self.raw {
            Some(q) if q.is_ascii() => contains_ascii_folded(line.as_bytes(), q),
            // Beyond ASCII: only in a line that is too.
            Some(_) => !line.is_ascii() && fold(line).0.contains(&self.folded),
            // Escaped in JSON: parsed and looked at.
            None => line.contains("\"user\"") || line.contains("\"assistant\""),
        }
    }

    /// The query's places in `text`, as byte ranges, in order, not overlapping.
    pub fn find(&self, text: &str) -> Vec<(usize, usize)> {
        let (folded, starts) = fold(text);
        let mut out = Vec::new();
        let mut from = 0;
        while let Some(at) = folded[from..].find(&self.folded) {
            let start = from + at;
            let end = start + self.folded.len();
            // Back to the text's bytes: from the character the match starts
            // in to the end of the one it ends in.
            let s = starts[start];
            let e = starts.get(end).copied().unwrap_or(text.len());
            let e = if end < folded.len() && starts[end] == starts[end - 1] { next_char(text, starts[end]) } else { e };
            if out.last().is_none_or(|&(_, last)| s >= last) && e > s {
                out.push((s, e));
            }
            from = end.max(start + 1);
            while !folded.is_char_boundary(from) {
                from += 1;
            }
        }
        out
    }
}

/// The end of the character at `at`.
fn next_char(text: &str, at: usize) -> usize {
    text[at..].chars().next().map_or(text.len(), |c| at + c.len_utf8())
}

/// Text in lower case, with where each of its bytes came from in `text`.
fn fold(text: &str) -> (String, Vec<usize>) {
    if text.is_ascii() {
        return (text.to_ascii_lowercase(), (0..text.len()).collect());
    }
    let mut out = String::with_capacity(text.len());
    let mut starts = Vec::with_capacity(text.len());
    for (i, c) in text.char_indices() {
        for l in c.to_lowercase() {
            let before = out.len();
            out.push(l);
            starts.extend(std::iter::repeat_n(i, out.len() - before));
        }
    }
    (out, starts)
}

/// Whether `hay` holds `needle` (lower-case ASCII), ASCII case aside.
fn contains_ascii_folded(hay: &[u8], needle: &[u8]) -> bool {
    let Some(&first) = needle.first() else { return true };
    if hay.len() < needle.len() {
        return false;
    }
    let upper = first.to_ascii_uppercase();
    let last = hay.len() - needle.len();
    let mut i = 0;
    while i <= last {
        let b = hay[i];
        if (b == first || b == upper) && hay[i..i + needle.len()].iter().zip(needle).all(|(h, n)| h.to_ascii_lowercase() == *n) {
            return true;
        }
        i += 1;
    }
    false
}

/// Characters of context before a match, and after it.
const BEFORE: usize = 50;
const AFTER: usize = 110;

/// The text around the first of `found` (and any others that fit), on one
/// line; the ranges in it; how many of `found` it shows.
fn snippet(text: &str, found: &[(usize, usize)]) -> (String, Vec<(usize, usize)>, usize) {
    let (s, e) = found[0];
    let start = back_chars(text, s, BEFORE);
    // From a word's start, when one is near.
    let start = text[start..s].find(char::is_whitespace).filter(|w| *w < 20 && start > 0).map_or(start, |w| start + w + 1).min(s);
    let end = forward_chars(text, e, AFTER);
    let shown = found.iter().take_while(|(_, fe)| *fe <= end).count().max(1);
    let lead = if start > 0 { "…" } else { "" };
    let body: String = text[start..end].chars().map(|c| if c.is_whitespace() { ' ' } else { c }).collect();
    // White space kept one byte a character only where it was one.
    let same_len = body.len() == end - start;
    let mut out = String::with_capacity(body.len() + 6);
    out.push_str(lead);
    out.push_str(&body);
    if end < text.len() {
        out.push('…');
    }
    let ranges = found[..shown]
        .iter()
        .map(|&(a, b)| {
            if same_len {
                (lead.len() + a - start, lead.len() + b - start)
            } else {
                let shift = |x: usize| lead.len() + text[start..x].chars().map(|c| if c.is_whitespace() { 1 } else { c.len_utf8() }).sum::<usize>();
                (shift(a), shift(b))
            }
        })
        .collect();
    (out, ranges, shown)
}

fn back_chars(text: &str, from: usize, n: usize) -> usize {
    text[..from].char_indices().rev().nth(n.saturating_sub(1)).map_or(0, |(i, _)| i)
}

fn forward_chars(text: &str, from: usize, n: usize) -> usize {
    text[from..].char_indices().nth(n).map_or(text.len(), |(i, _)| from + i)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn user(uuid: &str, parent: Option<&str>, at: &str, text: &str) -> String {
        serde_json::json!({"type": "user", "uuid": uuid, "parentUuid": parent, "timestamp": at, "message": {"role": "user", "content": text}}).to_string()
    }

    fn said(uuid: &str, parent: &str, text: &str) -> String {
        serde_json::json!({"type": "assistant", "uuid": uuid, "parentUuid": parent, "timestamp": "2026-11-13T08:00:05Z", "message": {"role": "assistant", "content": [{"type": "text", "text": text}]}}).to_string()
    }

    fn tool(uuid: &str, parent: &str, command: &str, output: &str) -> Vec<String> {
        vec![
            serde_json::json!({"type": "assistant", "uuid": uuid, "parentUuid": parent, "message": {"role": "assistant", "content": [{"type": "tool_use", "id": format!("t-{uuid}"), "name": "Bash", "input": {"command": command}}]}}).to_string(),
            serde_json::json!({"type": "user", "uuid": format!("{uuid}-r"), "parentUuid": uuid, "message": {"role": "user", "content": [{"type": "tool_result", "tool_use_id": format!("t-{uuid}"), "content": output}]}}).to_string(),
        ]
    }

    fn write(dir: &Path, id: &str, title: &str, lines: &[String]) {
        let mut f = std::fs::File::create(dir.join(format!("{id}.jsonl"))).unwrap();
        writeln!(f, "{}", serde_json::json!({"type": "ai-title", "aiTitle": title, "sessionId": id})).unwrap();
        for l in lines {
            writeln!(f, "{l}").unwrap();
        }
    }

    fn listed(dir: &Path) -> Vec<SessionInfo> {
        crate::sessions::list_in(dir)
    }

    fn run(dir: &Path, query: &str, limits: Limits) -> Searched {
        search_in(dir, &listed(dir), &HashSet::new(), query, limits, &AtomicBool::new(false))
    }

    fn shown(h: &Hit) -> Vec<&str> {
        h.ranges.iter().map(|&(a, b)| &h.text[a..b]).collect()
    }

    #[test]
    fn prompts_and_answers_are_found_case_aside_tools_not() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        let mut lines = vec![
            user("p1", None, "2026-11-13T08:00:00Z", "Why does the Login cookie expire?"),
            said("a1", "p1", "The cookie is renewed in `auth.rs`:\n\n```rust\nfn renew_login() {}\n```"),
        ];
        lines.extend(tool("t1", "a1", "grep -rn login src", "src/auth.rs: login login login"));
        lines.push(serde_json::json!({"type": "assistant", "uuid": "th", "parentUuid": "t1-r", "message": {"content": [{"type": "thinking", "thinking": "the login again"}]}}).to_string());
        lines.push(serde_json::json!({"type": "user", "uuid": "m1", "isMeta": true, "message": {"content": "login context Claude Code adds"}}).to_string());
        write(d, "s1", "Cookies", &lines);
        write(d, "s2", "Other", &[user("x1", None, "2026-11-12T08:00:00Z", "nothing here")]);

        let r = run(d, "LOGIN", Limits::default());
        assert!(r.complete);
        assert_eq!((r.read, r.total), (2, 2));
        assert_eq!(r.found.len(), 1);
        let f = &r.found[0];
        assert_eq!((f.root.as_str(), f.title.as_str(), f.more), ("s1", "Cookies", false));
        let roles: Vec<MessageRole> = f.hits.iter().map(|h| h.role).collect();
        assert_eq!(roles, [MessageRole::User, MessageRole::Assistant], "the prompt and the answer, not the tool, its output, thinking or context");
        assert_eq!(shown(&f.hits[0]), ["Login"]);
        assert_eq!(f.hits[0].text, "Why does the Login cookie expire?");
        assert_eq!(f.hits[0].at, crate::transcript::parse_timestamp("2026-11-13T08:00:00Z").unwrap());
        assert_eq!((f.hits[0].uuid.as_str(), f.hits[0].session.as_str(), f.hits[0].nth), ("p1", "s1", 0));
        // The code block is the answer's text too, on one line.
        assert!(f.hits[1].text.contains("fn renew_login()"), "{}", f.hits[1].text);
        assert!(!f.hits[1].text.contains('\n'));
        assert_eq!(shown(&f.hits[1]), ["login"]);
        assert_eq!(f.hits[1].excerpt, shed_model::bookmarks::excerpt("The cookie is renewed in `auth.rs`:\n\n```rust\nfn renew_login() {}\n```"));
        assert!(run(d, "nowhere", Limits::default()).found.is_empty());
        assert!(run(d, "  ", Limits::default()).found.is_empty());
    }

    #[test]
    fn snippets_cut_around_the_match_and_count_it() {
        let long = format!("{} needle in the middle {} and the Needle again much later {}", "word ".repeat(40), "more ".repeat(40), "end ".repeat(5));
        let m = Matcher::new("needle").unwrap();
        let found = m.find(&long);
        assert_eq!(found.len(), 2);
        let (text, ranges, used) = snippet(&long, &found);
        assert_eq!(used, 1, "the second is too far to share a snippet");
        assert!(text.starts_with('…') && text.ends_with('…'), "{text}");
        assert_eq!(&text[ranges[0].0..ranges[0].1], "needle");
        assert!(text.chars().count() < 180, "{}", text.chars().count());
        // Close matches share one; beyond ASCII, ranges stay on the text's bytes.
        let close = "Größe und GRÖSSE: größe";
        let m = Matcher::new("grö").unwrap();
        let found = m.find(close);
        let (text, ranges, used) = snippet(close, &found);
        assert_eq!(used, 3);
        let got: Vec<&str> = ranges.iter().map(|&(a, b)| &text[a..b]).collect();
        assert_eq!(got, ["Grö", "GRÖ", "grö"]);
        // Line breaks of several bytes (a Unicode line separator) still line up.
        let odd = "first\u{2028}second needle";
        let (text, ranges, _) = snippet(odd, &Matcher::new("needle").unwrap().find(odd));
        assert_eq!(&text[ranges[0].0..ranges[0].1], "needle");
        assert_eq!(text, "first second needle");
    }

    #[test]
    fn matching_folds_case_beyond_ascii() {
        let m = Matcher::new("İstanbul").unwrap();
        // 'İ' lowercases to two characters: the match still maps to the text.
        let t = "in İSTANBUL and istanbul";
        let got: Vec<&str> = m.find(t).iter().map(|&(a, b)| &t[a..b]).collect();
        assert_eq!(got, ["İSTANBUL"]);
        let m = Matcher::new("say \"hi\"").unwrap();
        assert!(m.raw.is_none(), "escaped in JSON: lines are parsed");
        assert_eq!(m.find("they say \"HI\" twice").len(), 1);
    }

    #[test]
    fn hits_per_conversation_and_conversations_are_capped() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        for i in 0..5 {
            let lines: Vec<String> = (0..4).map(|j| user(&format!("u{i}-{j}"), None, &format!("2026-11-1{i}T08:00:00Z"), &format!("apple number {j}"))).collect();
            write(d, &format!("s{i}"), &format!("Fruit {i}"), &lines);
        }
        let r = run(d, "apple", Limits { per_conversation: 2, conversations: 3, time: Duration::from_secs(10) });
        assert_eq!(r.found.len(), 3);
        assert!(!r.complete, "stopped at the limit");
        assert!(r.found.iter().all(|f| f.hits.len() == 2 && f.more));
        // Told to stop: nothing read.
        let r = search_in(d, &listed(d), &HashSet::new(), "apple", Limits::default(), &AtomicBool::new(true));
        assert!(r.found.is_empty() && !r.complete);
        // Out of time.
        let r = run(d, "apple", Limits { time: Duration::ZERO, ..Limits::default() });
        assert!(!r.complete);
    }

    #[test]
    fn a_conversation_in_several_files_is_found_once() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        write(d, "a", "Board", &[user("p1", None, "2026-11-13T08:00:00Z", "rework the board"), said("r1", "p1", "The board is reworked.")]);
        // Continued in a new file that copies the first's messages, then goes on.
        write(d, "b", "Board", &[said("r1", "p1", "The board is reworked."), user("p2", Some("r1"), "2026-11-13T12:00:00Z", "and the board's colours")]);
        let r = run(d, "board", Limits::default());
        assert_eq!(r.found.len(), 1, "{:?}", r.found);
        let f = &r.found[0];
        assert_eq!(f.parts, 2);
        let at: Vec<(&str, &str)> = f.hits.iter().map(|h| (h.uuid.as_str(), h.session.as_str())).collect();
        assert_eq!(f.hits.len(), 3, "{at:?}");
        assert!(at.contains(&("p2", "b")), "the later prompt, in the file that has it: {at:?}");
        assert_eq!(at.iter().filter(|(u, _)| *u == "p1").count(), 1, "a copied message once: {at:?}");
        // A private tab's file is not read, nor named.
        let hidden: HashSet<String> = ["b".to_string()].into();
        let r = search_in(d, &listed(d), &hidden, "colours", Limits::default(), &AtomicBool::new(false));
        assert!(r.found.is_empty(), "{:?}", r.found);
        let r = search_in(d, &listed(d), &hidden, "board", Limits::default(), &AtomicBool::new(false));
        assert_eq!((r.found[0].tip.as_str(), r.found[0].parts, r.found[0].hits.len()), ("a", 1, 2));
    }

    #[test]
    fn a_fork_is_a_conversation_of_its_own() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        write(d, "a", "Original", &[user("p1", None, "2026-11-13T08:00:00Z", "plan the kitchen"), said("r1", "p1", "Planned.")]);
        write(d, "f", "Fork", &[user("p1", None, "2026-11-13T08:00:00Z", "plan the kitchen"), said("r1", "p1", "Planned."), user("p2", Some("r1"), "2026-11-14T08:00:00Z", "now the kitchen tiles")]);
        crate::sessions::note_origin_in(d, "f", "a", true).unwrap();
        let r = run(d, "kitchen", Limits::default());
        let mut roots: Vec<&str> = r.found.iter().map(|f| f.root.as_str()).collect();
        roots.sort();
        assert_eq!(roots, ["a", "f"], "both hold it");
        let fork = r.found.iter().find(|f| f.root == "f").unwrap();
        assert_eq!(fork.hits.len(), 2);
    }

    #[test]
    fn slash_commands_and_shed_prompts() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        write(
            d,
            "s",
            "Cmds",
            &[
                user("p0", None, "2026-11-13T08:00:00Z", "look at the code"),
                user("p1", None, "2026-11-13T08:00:00Z", "<command-name>/review</command-name>\n<command-args>the parser</command-args>"),
                user("p2", None, "2026-11-13T08:00:00Z", "<local-command-stdout>parser output</local-command-stdout>"),
            ],
        );
        let r = run(d, "parser", Limits::default());
        let texts: Vec<&str> = r.found.iter().flat_map(|f| &f.hits).map(|h| h.text.as_str()).collect();
        assert_eq!(texts, ["/review the parser"], "the command as shown; its output is a note");
    }

    /// Timings on a folder of generated sessions (some hundreds, ~1 GB):
    /// `cargo test -p shed-ai --release -- --ignored --nocapture timing`.
    #[test]
    #[ignore]
    fn timing_on_a_large_folder() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        let sessions = 400;
        let chunk = "Lorem ipsum dolor sit amet, consectetur adipiscing elit, sed do eiusmod tempor incididunt ut labore. ".repeat(40);
        let started = Instant::now();
        let mut bytes = 0u64;
        for s in 0..sessions {
            let mut lines = Vec::new();
            let mut parent: Option<String> = None;
            for t in 0..120 {
                let p = format!("p{s}-{t}");
                lines.push(user(&p, parent.as_deref(), "2026-11-13T08:00:00Z", &format!("prompt {t} about the module number {s}")));
                let a = format!("a{s}-{t}");
                lines.push(said(&a, &p, &format!("Answer {t}: {}", &chunk[..600])));
                // Tool output is most of a real session's bytes.
                let tool_lines = tool(&format!("t{s}-{t}"), &a, "cat src/lib.rs", &chunk.repeat(4));
                lines.extend(tool_lines);
                parent = Some(format!("t{s}-{t}-r"));
            }
            if s % 97 == 0 {
                lines.push(user(&format!("needle{s}"), parent.as_deref(), "2026-11-13T09:00:00Z", "where is the zanzibar flag set?"));
            }
            write(d, &format!("{s:08}-0000-0000-0000-000000000000"), &format!("Session {s}"), &lines);
            bytes += std::fs::metadata(d.join(format!("{s:08}-0000-0000-0000-000000000000.jsonl"))).unwrap().len();
        }
        eprintln!("generated {sessions} sessions, {} MB, in {:?}", bytes / 1_000_000, started.elapsed());
        let t = Instant::now();
        let list = listed(d);
        eprintln!("list_sessions: {:?} ({} sessions)", t.elapsed(), list.len());
        for q in ["zanzibar", "module number 7", "Lorem", "ünïcode"] {
            let t = Instant::now();
            let r = search_in(d, &list, &HashSet::new(), q, Limits { time: Duration::from_secs(60), ..Limits::default() }, &AtomicBool::new(false));
            eprintln!("search {q:?}: {:?}, {} conversations found, {}/{} read, complete {}", t.elapsed(), r.found.len(), r.read, r.total, r.complete);
        }
    }
}

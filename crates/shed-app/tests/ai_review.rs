//! The review's snapshots end to end, with a stand-in for Claude Code that
//! edits files: each turn's snapshot is noted on the tab before its
//! message goes out and filled in off the keeper's lock, saved with the
//! bench; This turn and This session then differ, another session's edit
//! made meanwhile is set apart, and a repository only `cd`'d into is not
//! in the review.

mod common;

use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use common::{Client, start_in};
use shed_ai::Entry;
use shed_model::{BenchId, Shed, TabId};
use shed_proto::{ClientMsg, Frame, KeeperMsg, ShowTarget};
use shed_review::{Layer, Scope};

fn tree_until(c: &mut Client, what: &str, ok: impl Fn(&Shed) -> bool) -> Shed {
    if ok(&c.tree) {
        return c.tree.clone();
    }
    c.until(what, |f, _| match f {
        Frame::Keeper(KeeperMsg::TreeChanged(t)) if ok(t) => Some(t.clone()),
        _ => None,
    })
}

fn ai(t: &Shed, tab: TabId) -> shed_model::AiTab {
    t.tab(tab).and_then(|t| t.ai_info()).cloned().unwrap()
}

/// Follows the conversation (and the tree) until `done` says so.
fn entries_until(c: &mut Client, tab: TabId, entries: &mut Vec<Entry>, what: &str, done: impl Fn(&[Entry], &Shed) -> bool) {
    if done(entries, &c.tree) {
        return;
    }
    c.until(what, |f, tree| {
        if let Frame::Keeper(KeeperMsg::AiUpdate { tab: t, from, entries: e, .. }) = f
            && *t == tab
        {
            entries.truncate(*from as usize);
            entries.extend(e.iter().cloned());
        }
        done(entries, tree).then_some(())
    });
}

fn git(dir: &Path, args: &[&str]) {
    let ok = std::process::Command::new("git").arg("-C").arg(dir).args(args).output().unwrap();
    assert!(ok.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&ok.stderr));
}

fn repo(dir: &Path) {
    std::fs::create_dir_all(dir).unwrap();
    git(dir, &["init", "-q", "-b", "main"]);
    for (k, v) in [("user.email", "t@example.com"), ("user.name", "T"), ("commit.gpgsign", "false")] {
        git(dir, &["config", k, v]);
    }
    std::fs::write(dir.join("a.txt"), "a\n").unwrap();
    git(dir, &["add", "-A"]);
    git(dir, &["commit", "-qm", "first"]);
}

fn listed(found: &shed_review::Found) -> Vec<(String, String, bool)> {
    found
        .changes
        .iter()
        .map(|c| {
            let layer = match &c.layer {
                Layer::Unstaged { untracked: true } => "new",
                Layer::Unstaged { .. } => "not staged",
                Layer::Staged => "staged",
                Layer::Committed { .. } => "committed",
                Layer::File => "file",
            };
            (format!("{}/{}", found.repos[c.repo].name, c.path), layer.to_string(), c.meanwhile)
        })
        .collect()
}

#[test]
fn each_turn_is_reviewed_from_its_snapshot() {
    let dir = tempfile::tempdir().unwrap();
    let (work, lib) = (dir.path().join("work"), dir.path().join("lib"));
    repo(&work);
    repo(&lib);
    // Someone's work in the other repository, not this session's.
    std::fs::write(lib.join("dirty.txt"), "not ours\n").unwrap();
    // "one" changes a.txt; "two" writes b.txt and looks around in lib, while
    // another session (no tool call here) writes theirs.txt.
    let fake = dir.path().join("claude");
    std::fs::write(
        &fake,
        format!(
            r#"#!/usr/bin/env python3
import json, sys, time
def out(m):
    print(json.dumps(m), flush=True)
def tool(id, name, input, result):
    out({{"type": "assistant", "message": {{"id": "m" + id, "content": [{{"type": "tool_use", "id": id, "name": name, "input": input}}]}}}})
    out({{"type": "user", "message": {{"role": "user", "content": [{{"type": "tool_result", "tool_use_id": id, "content": result}}]}}}})
for line in sys.stdin:
    m = json.loads(line)
    if m.get("type") == "control_request":
        out({{"type": "control_response", "response": {{"subtype": "success", "request_id": m["request_id"], "response": {{"commands": [], "models": []}}}}}})
    elif m.get("type") == "user":
        text = m["message"]["content"]
        out({{"type": "system", "subtype": "init", "session_id": "s-review", "model": "claude-test", "cwd": "{work}"}})
        # (Claude takes a moment before it changes anything.)
        time.sleep(0.3)
        if text == "one":
            open("{work}/a.txt", "w").write("a, by Claude\n")
            tool("t1", "Write", {{"file_path": "{work}/a.txt", "content": "a, by Claude\n"}}, "ok")
        elif text == "two":
            open("{work}/b.txt", "w").write("b\n")
            tool("t2", "Write", {{"file_path": "{work}/b.txt", "content": "b\n"}}, "ok")
            tool("t3", "Bash", {{"command": "cd {lib} && ls", "description": "Look"}}, "a.txt dirty.txt")
            open("{work}/theirs.txt", "w").write("another session's\n")
        out({{"type": "assistant", "message": {{"id": "m" + str(time.time()), "content": [{{"type": "text", "text": "Done: " + text}}]}}}})
        out({{"type": "result", "subtype": "success", "duration_ms": 10, "total_cost_usd": 0.01}})
"#,
            work = work.display(),
            lib = lib.display(),
        ),
    )
    .unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    // SAFETY: only the keeper's AI code reads it, and only this test sets it.
    unsafe { std::env::set_var("SHED_CLAUDE", &fake) };

    let env = start_in(dir.path(), "shedd.sock");
    let mut c = Client::connect(&env.socket);
    c.msg(ClientMsg::Show(ShowTarget::NewBench { name: Some("review".into()), cwd: None }));
    let bench: BenchId = c.until("show", |f, _| match f {
        Frame::Keeper(KeeperMsg::Show { bench }) => Some(*bench),
        _ => None,
    });
    c.msg(ClientMsg::Attach { bench: Some(bench) });
    tree_until(&mut c, "bench", |t| t.bench(bench).is_some());
    c.msg(ClientMsg::NewAiTab { bench, folder: work.clone() });
    let tree = tree_until(&mut c, "ai tab", |t| t.bench(bench).is_some_and(|b| b.tabs.iter().any(|t| t.ai_info().is_some())));
    let tab = tree.bench(bench).unwrap().tabs.iter().find(|t| t.ai_info().is_some()).unwrap().id;
    c.msg(ClientMsg::AiWatch { tab });

    // The first turn: its snapshot is noted as the message goes (pending,
    // taken off the lock), then filled in; the session's first.
    let mut entries = Vec::new();
    c.msg(ClientMsg::AiSend { tab, text: "one".into(), images: Vec::new() });
    let t = tree_until(&mut c, "a pending snapshot", |t| ai(t, tab).snapshots.iter().any(|s| s.pending));
    assert_eq!(ai(&t, tab).snapshots.len(), 1);
    let t = tree_until(&mut c, "the snapshot taken", |t| ai(t, tab).snapshots.first().is_some_and(|s| !s.pending));
    let first = ai(&t, tab).snapshots[0].clone();
    assert!(first.prompt && first.first && !first.uuid.is_empty());
    assert_eq!(first.repos.iter().map(|r| r.root.clone()).collect::<Vec<_>>(), [work.canonicalize().unwrap()]);
    entries_until(&mut c, tab, &mut entries, "turn one", |e, _| e.iter().any(|x| matches!(x, Entry::Assistant { text, .. } if text == "Done: one")));
    // The snapshot was taken before Claude's change: the turn shows it.
    let found = shed_review::read_tab(&ai(&c.tree, tab), &entries, Scope::Turn);
    assert_eq!(listed(&found), [("work/a.txt".to_string(), "not staged".to_string(), false)]);

    // The second turn.
    c.msg(ClientMsg::AiSend { tab, text: "two".into(), images: Vec::new() });
    entries_until(&mut c, tab, &mut entries, "turn two", |e, t| {
        e.iter().any(|x| matches!(x, Entry::Assistant { text, .. } if text == "Done: two")) && ai(t, tab).snapshots.len() == 2 && ai(t, tab).snapshots.iter().all(|s| !s.pending)
    });
    let tab_now = ai(&c.tree, tab);
    let second = &tab_now.snapshots[1];
    assert!(second.prompt && !second.first);
    let turn = shed_review::read_tab(&tab_now, &entries, Scope::Turn);
    let session = shed_review::read_tab(&tab_now, &entries, Scope::Session);
    let row = |p: &str, l: &str, m: bool| (p.to_string(), l.to_string(), m);
    // This turn: b.txt, and theirs.txt apart; this session: a.txt too.
    assert_eq!(listed(&turn), [row("work/b.txt", "new", false), row("work/theirs.txt", "new", true)]);
    assert_eq!(listed(&session), [row("work/a.txt", "not staged", false), row("work/b.txt", "new", false), row("work/theirs.txt", "new", true)]);
    assert_eq!(turn.meanwhile_title(), shed_review::MEANWHILE_BY_COMMAND, "a command ran in the turn");
    // lib, only cd'd into, is in neither.
    for found in [&turn, &session] {
        assert_eq!(found.repos.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(), ["work"]);
        assert_eq!(found.fallback, None);
    }

    // Saved with the bench (none pending), and read back the same.
    let benches = dir.path().join("benches");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let saved = loop {
        let found = std::fs::read_dir(&benches).into_iter().flatten().flatten().filter_map(|e| std::fs::read_to_string(e.path()).ok()).find(|text| text.matches("[[tabs.ai.snapshots]]").count() == 2);
        if let Some(text) = found {
            break text;
        }
        assert!(std::time::Instant::now() < deadline, "the bench was never saved with its snapshots");
        std::thread::sleep(std::time::Duration::from_millis(100));
    };
    let (back, _) = shed_save::SavedBench::from_toml(&saved).unwrap().to_bench().unwrap();
    let back = back.tabs.iter().find_map(|t| t.ai_info()).unwrap();
    assert_eq!(back.snapshots, tab_now.snapshots);
    assert_eq!(listed(&shed_review::read_tab(back, &entries, Scope::Session)), listed(&session));
}

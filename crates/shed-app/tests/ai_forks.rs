//! A fork made in an AI tab (Fork, or Duplicate Tab) is noted by Shed as
//! one, beside Claude Code's files: listed as a conversation of its own,
//! not a part of the one it was forked from, and not deleted with it.

mod common;

use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::time::{Duration, Instant};

use common::{Client, start_in};
use shed_ai::Entry;
use shed_model::{AiActivity, AiTab, BenchId, Shed, TabId};
use shed_proto::{ClientMsg, Frame, KeeperMsg, ShowTarget};

fn tree_until(c: &mut Client, what: &str, ok: impl Fn(&Shed) -> bool) -> Shed {
    if ok(&c.tree) {
        return c.tree.clone();
    }
    c.until(what, |f, _| match f {
        Frame::Keeper(KeeperMsg::TreeChanged(t)) if ok(t) => Some(t.clone()),
        _ => None,
    })
}

fn ai_until(c: &mut Client, tab: TabId, what: &str, ok: impl Fn(&AiTab) -> bool) -> AiTab {
    let t = tree_until(c, what, |t| t.tab(tab).and_then(|t| t.ai_info()).is_some_and(&ok));
    t.tab(tab).and_then(|t| t.ai_info()).unwrap().clone()
}

/// Until the tab's conversation says Claude is done.
fn answered(c: &mut Client, tab: TabId) {
    let mut entries: Vec<Entry> = Vec::new();
    c.until("the answer", |f, _| {
        if let Frame::Keeper(KeeperMsg::AiUpdate { tab: t, from, entries: e, .. }) = f
            && *t == tab
        {
            entries.truncate(*from as usize);
            entries.extend(e.iter().cloned());
        }
        entries.iter().any(|e| matches!(e, Entry::Notice { text, .. } if text.starts_with("Done"))).then_some(())
    });
}

/// The tab's whole conversation, once the keeper sends it (as it does when
/// it reads a session), with a prompt `wanted`; the entry of each prompt.
fn prompts_shown(c: &mut Client, tab: TabId, wanted: &str) -> Vec<(String, u32)> {
    c.until("the conversation", |f, _| match f {
        Frame::Keeper(KeeperMsg::AiUpdate { tab: t, from: 0, entries, .. }) if *t == tab => {
            let prompts: Vec<(String, u32)> = entries.iter().enumerate().filter_map(|(i, e)| if let Entry::User { text, .. } = e { Some((text.clone(), i as u32)) } else { None }).collect();
            prompts.iter().any(|(p, _)| p == wanted).then_some(prompts)
        }
        _ => None,
    })
}

/// A stand-in for `claude` that keeps session files as Claude Code does:
/// in `$CLAUDE_CONFIG_DIR/projects/<folder>/<id>.jsonl`, a fork
/// (`--fork-session`) a copy of the session it resumes (the same message
/// ids and times) that goes on. It answers each prompt with a recorded turn.
fn fake_claude(dir: &Path) -> std::path::PathBuf {
    let stream = concat!(env!("CARGO_MANIFEST_DIR"), "/../shed-ai/tests/streams/edit-and-bash.jsonl");
    let fake = dir.join("claude");
    std::fs::write(
        &fake,
        format!(
            r#"#!/usr/bin/env python3
import datetime, json, os, re, sys, uuid
args = sys.argv[1:]
resume = args[args.index("--resume") + 1] if "--resume" in args else None
fork = "--fork-session" in args
sid = str(uuid.uuid4()) if fork or not resume else resume
open("claude.log", "a").write("start " + sid + " " + " ".join(args) + "\n")
d = os.path.join(os.environ["CLAUDE_CONFIG_DIR"], "projects", re.sub("[^A-Za-z0-9]", "-", os.getcwd()))
os.makedirs(d, exist_ok=True)
path = os.path.join(d, sid + ".jsonl")
now = lambda: datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%S.%fZ")
last = None
at = args[args.index("--resume-session-at") + 1] if "--resume-session-at" in args else None
if resume:
    copied = []
    for line in open(os.path.join(d, resume + ".jsonl")):
        r = json.loads(line)
        if r.get("uuid") and (at is None or last != at):
            last = r["uuid"]
            r["sessionId"] = sid
            copied.append(json.dumps(r) + "\n")
    if fork:
        open(path, "w").write("".join(copied))
recs = [r.strip().replace("bacce851-a991-4454-b02a-2d0dca87d701", sid) for r in open("{stream}") if '"control_response"' not in r]
for line in sys.stdin:
    m = json.loads(line)
    if m.get("type") == "control_request" and m["request"]["subtype"] == "initialize":
        reply = {{"commands": [], "models": []}}
        print(json.dumps({{"type": "control_response", "response": {{"subtype": "success", "request_id": m["request_id"], "response": reply}}}}), flush=True)
    elif m.get("type") == "user":
        content = m["message"]["content"]
        text = content if isinstance(content, str) else " ".join(b.get("text", "") for b in content)
        u, a = m.get("uuid") or str(uuid.uuid4()), str(uuid.uuid4())
        with open(path, "a") as f:
            f.write(json.dumps({{"type": "user", "uuid": u, "parentUuid": last, "timestamp": now(), "sessionId": sid, "message": {{"role": "user", "content": text}}}}) + "\n")
            f.write(json.dumps({{"type": "assistant", "uuid": a, "parentUuid": u, "timestamp": now(), "sessionId": sid, "message": {{"role": "assistant", "content": [{{"type": "text", "text": "ok"}}]}}}}) + "\n")
        last = a
        for r in recs:
            print(r, flush=True)
"#
        ),
    )
    .unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    fake
}

/// Until Shed has noted `id` (off the keeper's lock, so a moment after).
fn noted(folder: &Path, id: &str) -> serde_json::Value {
    let file = shed_ai::sessions::sessions_dir(folder).join(shed_ai::sessions::ORIGINS_FILE);
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        let notes: Option<serde_json::Value> = std::fs::read(&file).ok().and_then(|b| serde_json::from_slice(&b).ok());
        if let Some(n) = notes.as_ref().and_then(|n| n["sessions"].get(id)) {
            return n.clone();
        }
        assert!(Instant::now() < until, "{id} not noted in {}", file.display());
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn a_fork_is_a_conversation_of_its_own() {
    let dir = tempfile::tempdir().unwrap();
    // Claude Code's sessions in a folder of the test's, never the user's.
    let claude_dir = dir.path().join("claude-config");
    // SAFETY: set before the keeper starts; only this test (its own process) sets them.
    unsafe {
        std::env::set_var("CLAUDE_CONFIG_DIR", &claude_dir);
        std::env::set_var("SHED_CLAUDE", fake_claude(dir.path()));
    }
    let folder = dir.path().join("project");
    std::fs::create_dir_all(&folder).unwrap();

    let env = start_in(dir.path(), "shedd.sock");
    let mut c = Client::connect(&env.socket);
    c.msg(ClientMsg::Show(ShowTarget::NewBench { name: Some("ai".into()), cwd: None }));
    let bench: BenchId = c.until("show", |f, _| match f {
        Frame::Keeper(KeeperMsg::Show { bench }) => Some(*bench),
        _ => None,
    });
    c.msg(ClientMsg::Attach { bench: Some(bench) });
    tree_until(&mut c, "bench", |t| t.bench(bench).is_some());
    c.msg(ClientMsg::NewAiTab { bench, folder: folder.clone() });
    let tree = tree_until(&mut c, "ai tab", |t| t.bench(bench).is_some_and(|b| b.tabs.iter().any(|t| t.ai_info().is_some())));
    let tab = tree.bench(bench).unwrap().tabs.iter().find(|t| t.ai_info().is_some()).unwrap().id;
    c.msg(ClientMsg::AiWatch { tab });

    // A conversation of two prompts.
    for text in ["count the lines", "and the words"] {
        c.msg(ClientMsg::AiSend { tab, text: text.into(), images: Vec::new() });
        answered(&mut c, tab);
    }
    let first = ai_until(&mut c, tab, "its id", |a| a.session.is_some() && a.activity == AiActivity::Idle).session.unwrap();

    // Forked, and sent to: a new session, noted as a fork of the first.
    c.msg(ClientMsg::AiForkSession { tab, session: first.clone() });
    ai_until(&mut c, tab, "the fork", |a| a.session.is_none() && a.fork_of.as_deref() == Some(first.as_str()));
    c.msg(ClientMsg::AiSend { tab, text: "count again".into(), images: Vec::new() });
    answered(&mut c, tab);
    let fork = ai_until(&mut c, tab, "the fork's own session", |a| a.session.as_ref().is_some_and(|s| *s != first) && a.activity == AiActivity::Idle).session.unwrap();
    let note = noted(&folder, &fork);
    assert_eq!((note["of"].as_str(), note["fork"].as_bool()), (Some(first.as_str()), Some(true)), "{note}");
    assert_eq!(note["title"].as_str(), Some("count the lines"), "the original's title kept: {note}");

    // Listed on its own, marked; deleting the first would leave it.
    let listed = shed_ai::list_sessions(&folder);
    let get = |l: &[shed_ai::SessionInfo], id: &str| l.iter().find(|s| s.id == id).cloned().unwrap();
    let f = get(&listed, &fork);
    assert_eq!((f.parent.as_deref(), f.depth, f.prompts), (None, 0, 3), "{listed:#?}");
    assert_eq!(f.fork, Some(shed_ai::ForkOf { of: first.clone(), title: "count the lines".into(), after: Some(2) }));
    assert!(shed_ai::going_on_from(&listed, &first).is_empty());
    let rows = shed_ai::session_rows(&listed, Vec::new(), &Default::default(), "");
    assert_eq!(rows.iter().filter(|r| matches!(r, shed_ai::SessionRow::Conversation { .. })).count(), 2, "{rows:#?}");

    // Duplicating the tab forks the session it shows (the fork), likewise.
    c.msg(ClientMsg::DuplicateTab { tab, after: true });
    let tree = tree_until(&mut c, "the copy", |t| t.bench(bench).is_some_and(|b| b.tabs.iter().filter(|t| t.ai_info().is_some()).count() == 2));
    let copy = tree.bench(bench).unwrap().tabs.iter().find(|t| t.id != tab && t.ai_info().is_some()).unwrap().id;
    assert_eq!(tree.tab(copy).unwrap().ai_info().unwrap().fork_of.as_deref(), Some(fork.as_str()));
    c.msg(ClientMsg::AiWatch { tab: copy });
    c.msg(ClientMsg::AiSend { tab: copy, text: "count once more".into(), images: Vec::new() });
    answered(&mut c, copy);
    let again = ai_until(&mut c, copy, "the copy's own session", |a| a.session.as_ref().is_some_and(|s| *s != fork) && a.activity == AiActivity::Idle).session.unwrap();
    let note = noted(&folder, &again);
    assert_eq!((note["of"].as_str(), note["fork"].as_bool()), (Some(fork.as_str()), Some(true)), "{note}");
    let listed = shed_ai::list_sessions(&folder);
    let g = get(&listed, &again);
    assert_eq!((g.parent.as_deref(), g.fork.as_ref().map(|f| (f.of.as_str(), f.after))), (None, Some((fork.as_str(), Some(3)))), "{listed:#?}");

    // Going on in the original's session notes nothing: the same file.
    c.msg(ClientMsg::AiOpenSession { tab, session: Some(first.clone()) });
    ai_until(&mut c, tab, "the first again", |a| a.session.as_deref() == Some(first.as_str()));
    c.msg(ClientMsg::AiSend { tab, text: "and the bytes".into(), images: Vec::new() });
    answered(&mut c, tab);
    let listed = shed_ai::list_sessions(&folder);
    assert_eq!(listed.len(), 3, "{listed:#?}");
    assert_eq!(get(&listed, &first).prompts, 3);
    // The fork goes on after the first's second prompt, now from its middle.
    assert_eq!(get(&listed, &fork).fork.and_then(|f| f.after), Some(2));

    // An earlier message of the first edited: a branch of it, as before.
    c.msg(ClientMsg::AiOpenSession { tab, session: Some(fork.clone()) });
    ai_until(&mut c, tab, "the fork again", |a| a.session.as_deref() == Some(fork.as_str()));
    c.msg(ClientMsg::AiOpenSession { tab, session: Some(first.clone()) });
    let shown = prompts_shown(&mut c, tab, "and the bytes");
    let second = shown.iter().find(|(p, _)| p == "and the words").unwrap().1;
    c.msg(ClientMsg::AiRevert { tab, entry: second, files: false });
    c.msg(ClientMsg::AiSend { tab, text: "and the words, again".into(), images: Vec::new() });
    answered(&mut c, tab);
    let branch = ai_until(&mut c, tab, "the branch", |a| a.session.as_ref().is_some_and(|s| *s != first) && a.activity == AiActivity::Idle).session.unwrap();
    let note = noted(&folder, &branch);
    assert_eq!((note["of"].as_str(), note["fork"].as_bool()), (Some(first.as_str()), Some(false)), "{note}");
    let listed = shed_ai::list_sessions(&folder);
    let b = get(&listed, &branch);
    assert_eq!((b.parent.as_deref(), b.branched, b.from, b.fork), (Some(first.as_str()), true, 1, None), "{listed:#?}");
    assert_eq!(shed_ai::going_on_from(&listed, &first), std::slice::from_ref(&branch));

    // An earlier message edited in a fork not started yet: still a fork.
    c.msg(ClientMsg::AiForkSession { tab, session: first.clone() });
    let shown = prompts_shown(&mut c, tab, "and the bytes");
    let second = shown.iter().find(|(p, _)| p == "and the words").unwrap().1;
    c.msg(ClientMsg::AiRevert { tab, entry: second, files: false });
    c.msg(ClientMsg::AiSend { tab, text: "and the words, forked".into(), images: Vec::new() });
    answered(&mut c, tab);
    let edited = ai_until(&mut c, tab, "the edited fork", |a| a.session.as_ref().is_some_and(|s| ![&first, &branch].contains(&s)) && a.activity == AiActivity::Idle).session.unwrap();
    let note = noted(&folder, &edited);
    assert_eq!((note["of"].as_str(), note["fork"].as_bool()), (Some(first.as_str()), Some(true)), "{note}");
    let listed = shed_ai::list_sessions(&folder);
    let e = get(&listed, &edited);
    assert_eq!((e.parent.as_deref(), e.fork.as_ref().map(|f| (f.of.as_str(), f.after))), (None, Some((first.as_str(), Some(1)))), "{listed:#?}");
    c.msg(ClientMsg::AiOpenSession { tab, session: None });
    ai_until(&mut c, tab, "a new session", |a| a.session.is_none() && a.fork_of.is_none());

    // The first deleted (with its branch): its forks stay, still naming it.
    c.msg(ClientMsg::AiDeleteSession { tab, session: first.clone() });
    let done = c.until("deleted", |f, _| match f {
        Frame::Keeper(KeeperMsg::Done(d)) => Some(Ok(d.clone())),
        Frame::Keeper(KeeperMsg::Error(e)) => Some(Err(e.clone())),
        _ => None,
    });
    assert_eq!(done.as_deref(), Ok("deleted the session and 1 later session"));
    let listed = shed_ai::list_sessions(&folder);
    let mut ids: Vec<&str> = listed.iter().map(|s| s.id.as_str()).collect();
    ids.sort();
    let mut want = [fork.as_str(), again.as_str(), edited.as_str()];
    want.sort();
    assert_eq!(ids, want);
    assert_eq!(get(&listed, &fork).fork, Some(shed_ai::ForkOf { of: first.clone(), title: "count the lines".into(), after: Some(2) }));
    // And it reads whole without the first's file.
    let t = shed_ai::load_session(&folder, &fork, None).unwrap();
    let prompts: Vec<String> = t.entries.iter().filter_map(|e| if let Entry::User { text, .. } = e { Some(text.clone()) } else { None }).collect();
    assert_eq!(prompts, ["count the lines", "and the words", "count again"]);
}

//! The spending stop and the agents Claude leaves working in the
//! background, end to end, with a stand-in for Claude Code: as the stop
//! starts to hold, background agents are stopped (`stop_task`), background
//! commands and watches are not; the notice names them (and one that would
//! not stop); the tab keeps them through a save and a load; Send Anyway
//! does not start them again, letting go does (Shed's message first, then
//! the queue); with the setting off, they wait for Resume Agents.

mod common;

use std::os::unix::fs::PermissionsExt;

use common::{Client, start_in};
use shed_ai::{Entry, NoteKind};
use shed_model::{BenchId, PaceStop, Shed, SpendStop, TabId};
use shed_proto::{AiChange, ClientMsg, Frame, KeeperMsg, ShowTarget};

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

fn ai_tab_of(t: &Shed, bench: BenchId) -> Option<TabId> {
    t.bench(bench)?.tabs.iter().find(|t| t.ai_info().is_some()).map(|t| t.id)
}

/// Follows the conversation until `done` says so.
fn entries_until(c: &mut Client, tab: TabId, entries: &mut Vec<Entry>, what: &str, done: impl Fn(&[Entry]) -> bool) {
    if done(entries) {
        return;
    }
    c.until(what, |f, _| {
        match f {
            Frame::Keeper(KeeperMsg::AiUpdate { tab: t, from, entries: e, .. }) if *t == tab => {
                entries.truncate(*from as usize);
                entries.extend(e.iter().cloned());
            }
            Frame::Keeper(KeeperMsg::AiEntries { tab: t, entries: changed, .. }) if *t == tab => {
                for (i, e) in changed {
                    if let Some(x) = entries.get_mut(*i as usize) {
                        *x = e.clone();
                    }
                }
            }
            _ => {}
        }
        done(entries).then_some(())
    });
}

fn log_lines(log: &std::path::Path, start: &str) -> Vec<String> {
    std::fs::read_to_string(log).unwrap_or_default().lines().filter(|l| l.starts_with(start)).map(String::from).collect()
}

fn wait_for(what: &str, ok: impl Fn() -> bool) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !ok() {
        assert!(std::time::Instant::now() < deadline, "{what}");
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

#[test]
fn the_spending_stop_stops_background_agents_and_starts_them_again() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("claude.log");
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    // "start" leaves three agents, a command and a watch working in the
    // background, then usage goes past the stop. Shed's message starts one
    // agent again. `stop_task` stops agents, except "a-stuck" (unknown).
    let fake = dir.path().join("claude");
    std::fs::write(
        &fake,
        format!(
            r#"#!/usr/bin/env python3
import json, sys, threading, time
log = open("{log}", "a", encoding="utf-8")
def out(m):
    print(json.dumps(m), flush=True)
def usage(used):
    out({{"type": "rate_limit_event", "rate_limit_info": {{"unifiedWindows": {{"five_hour": {{"utilization": used, "resetsAt": {five}}}, "seven_day": {{"utilization": 0.2, "resetsAt": {week}}}}}}}}})
def say(text):
    out({{"type": "assistant", "message": {{"id": "m" + str(time.time()), "content": [{{"type": "text", "text": text}}]}}}})
def tool(id, name, input, result, extra, task=None, task_type=None):
    out({{"type": "assistant", "message": {{"id": "m" + id, "content": [{{"type": "tool_use", "id": id, "name": name, "input": input}}]}}}})
    if task:
        out({{"type": "system", "subtype": "task_started", "task_id": task, "tool_use_id": id, "is_backgrounded": True, "task_type": task_type, "subagent_type": input.get("subagent_type", ""), "description": input.get("description", "")}})
    out({{"type": "user", "message": {{"role": "user", "content": [{{"type": "tool_result", "tool_use_id": id, "content": result}}]}}, "tool_use_result": extra}})
def agent(id, task, description, kind, prompt):
    tool(id, "Agent", {{"description": description, "subagent_type": kind, "run_in_background": True, "prompt": prompt}},
         "Async agent launched successfully.\nagentId: " + task + " (internal ID)", {{"status": "async_launched", "agentId": task, "outputFile": "/tmp/" + task}}, task, "local_agent")
def start(text):
    out({{"type": "system", "subtype": "init", "session_id": "s-agents", "model": "claude-test", "cwd": "{cwd}"}})
for line in sys.stdin:
    m = json.loads(line)
    if m.get("type") == "control_request":
        sub = m["request"]["subtype"]
        rid = m["request_id"]
        if sub == "stop_task":
            task = m["request"]["task_id"]
            log.write("stop_task " + task + "\n"); log.flush()
            if task == "a-stuck":
                out({{"type": "control_response", "response": {{"subtype": "error", "request_id": rid, "error": "No task found with ID: a-stuck"}}}})
            else:
                out({{"type": "control_response", "response": {{"subtype": "success", "request_id": rid, "response": {{}}}}}})
                out({{"type": "system", "subtype": "task_updated", "task_id": task, "patch": {{"status": "killed", "end_time": int(time.time() * 1000)}}}})
        else:
            log.write("control " + sub + "\n"); log.flush()
            out({{"type": "control_response", "response": {{"subtype": "success", "request_id": rid, "response": {{"commands": [], "models": []}}}}}})
    elif m.get("type") == "user":
        text = m["message"]["content"]
        log.write("user " + json.dumps(text, ensure_ascii=False) + "\n"); log.flush()
        start(text)
        if text == "start":
            agent("tu-tabs", "a-tabs", "find where tabs are counted", "Explore", "Find every place in the code where tabs are counted. " + "Look in every crate, carefully. " * 20)
            agent("tu-ci", "a-ci", "check CI", "general-purpose", "Look at the last CI run and say what failed.")
            agent("tu-stuck", "a-stuck", "stuck one", "general-purpose", "Never stops.")
            tool("tu-dev", "Bash", {{"command": "npm run dev", "description": "Dev server", "run_in_background": True}},
                 "Command running in background with ID: b-dev. Output is being written to: /tmp/b-dev.output", {{"backgroundTaskId": "b-dev"}}, "b-dev", "local_bash")
            tool("tu-logs", "Monitor", {{"description": "Watch the logs", "command": "tail -f app.log"}}, "Monitor started (task w-logs).", {{"taskId": "w-logs"}})
            say("Working on it in the background.")
            usage(0.5)
            out({{"type": "result", "subtype": "success", "duration_ms": 10, "total_cost_usd": 0.01}})
            # The agents spend: past the stop.
            threading.Timer(0.5, lambda: usage(0.85)).start()
            continue
        if text.startswith("<shed-note>"):
            agent("tu-again", "a-again", "find where tabs are counted", "Explore", "Find every place where tabs are counted.")
        say("On it: " + text[:20])
        usage(0.85)
        out({{"type": "result", "subtype": "success", "duration_ms": 10, "total_cost_usd": 0.01}})
"#,
            log = log.display(),
            cwd = dir.path().display(),
            five = now + 3600,
            week = now + 86400,
        ),
    )
    .unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    // SAFETY: only the keeper's AI code reads it, and only this test sets it.
    unsafe { std::env::set_var("SHED_CLAUDE", &fake) };
    std::fs::write(dir.path().join("shed.toml"), "[ai]\nstop_5h = 80\n").unwrap();

    let env = start_in(dir.path(), "shedd.sock");
    let mut c = Client::connect(&env.socket);
    c.msg(ClientMsg::Show(ShowTarget::NewBench { name: Some("agents".into()), cwd: None }));
    let bench: BenchId = c.until("show", |f, _| match f {
        Frame::Keeper(KeeperMsg::Show { bench }) => Some(*bench),
        _ => None,
    });
    c.msg(ClientMsg::Attach { bench: Some(bench) });
    tree_until(&mut c, "bench", |t| t.bench(bench).is_some());
    c.msg(ClientMsg::NewAiTab { bench, folder: dir.path().to_path_buf() });
    let tree = tree_until(&mut c, "ai tab", |t| ai_tab_of(t, bench).is_some());
    let tab = ai_tab_of(&tree, bench).unwrap();
    c.msg(ClientMsg::AiWatch { tab });
    tree_until(&mut c, "shed.toml's", |t| ai(t, tab).spend_default.five_hour == Some(80) && ai(t, tab).resumes_agents());

    // Past the stop with work in the background: the agents are asked to
    // stop, the command and the watch are left; the notice names them, and
    // says which would not stop.
    let mut entries = Vec::new();
    c.msg(ClientMsg::AiSend { tab, text: "start".into(), images: Vec::new() });
    let said = "Spending limit: 5-hour usage reached 85 % (your limit: 80 %). Stopped 2 background agents: “find where tabs are counted”, “check CI”. Could not stop “stuck one”: No task found with ID: a-stuck.";
    entries_until(&mut c, tab, &mut entries, "the notice", |e| e.iter().any(|x| matches!(x, Entry::Notice { text, .. } if text == said)));
    let mut asked = log_lines(&log, "stop_task");
    asked.sort();
    assert_eq!(asked, ["stop_task a-ci", "stop_task a-stuck", "stop_task a-tabs"], "agents only: the dev server and the watch go on");
    let tree = tree_until(&mut c, "kept on the tab", |t| ai(t, tab).held.is_some() && ai(t, tab).stopped_agents.len() == 2);
    let stopped = ai(&tree, tab).stopped_agents;
    assert_eq!(stopped.iter().map(|a| (a.task.as_str(), a.description.as_str(), a.agent.as_str())).collect::<Vec<_>>(), [
        ("a-tabs", "find where tabs are counted", "Explore"),
        ("a-ci", "check CI", "general-purpose")
    ]);
    assert!(stopped[0].prompt.starts_with("Find every place in the code") && stopped[1].session.as_deref() == Some("s-agents"));
    let running: Vec<String> = entries
        .iter()
        .filter_map(|e| match e {
            Entry::Tool(t) if t.run.as_ref().is_some_and(|r| r.running()) => Some(t.summary.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(running.len(), 3, "the command, the watch, and the agent that would not stop: {running:?}");

    // Send Anyway: that message goes, the agents do not start again.
    c.msg(ClientMsg::AiAllowOver { tab });
    c.msg(ClientMsg::AiSend { tab, text: "forced".into(), images: Vec::new() });
    entries_until(&mut c, tab, &mut entries, "the forced turn", |e| e.iter().filter(|x| matches!(x, Entry::Notice { text, .. } if text.starts_with("Done"))).count() == 2);
    std::thread::sleep(std::time::Duration::from_millis(500));
    assert_eq!(log_lines(&log, "user").len(), 2, "start and forced only");
    assert_eq!(ai(&c.tree, tab).stopped_agents.len(), 2, "still kept");

    // Saved with the bench, and back when it loads.
    c.msg(ClientMsg::CloseBench { bench });
    tree_until(&mut c, "closed", |t| t.bench(bench).is_none());
    let saved = std::fs::read_to_string(dir.path().join("benches/agents.toml")).unwrap();
    assert!(saved.contains("[[tabs.ai.stopped_agents]]") && saved.contains("check CI"), "{saved}");
    c.msg(ClientMsg::Show(ShowTarget::Load { name: "agents".into() }));
    let bench: BenchId = c.until("loaded", |f, _| match f {
        Frame::Keeper(KeeperMsg::Show { bench }) => Some(*bench),
        _ => None,
    });
    c.msg(ClientMsg::Attach { bench: Some(bench) });
    let tree = tree_until(&mut c, "the tab again", |t| ai_tab_of(t, bench).is_some_and(|tab| ai(t, tab).stopped_agents.len() == 2));
    let tab = ai_tab_of(&tree, bench).unwrap();
    assert_eq!(ai(&tree, tab).stopped_agents, stopped);
    c.msg(ClientMsg::AiWatch { tab });
    tree_until(&mut c, "held again", |t| ai(t, tab).held.is_some());
    // A message meanwhile waits in the queue.
    c.msg(ClientMsg::AiSend { tab, text: "queued one".into(), images: Vec::new() });
    tree_until(&mut c, "queued", |t| ai(t, tab).queued.len() == 1);

    // The stop raised: it lets go. Shed's message goes first (a note of
    // Shed's, not the user's), then the queue.
    let mut entries = Vec::new();
    c.msg(ClientMsg::AiChange { tab, change: AiChange::Spend(Some(SpendStop { five_hour: Some(90), week: None, pace: PaceStop::Off })) });
    wait_for("the queue after Shed's message", || log_lines(&log, "user").len() == 4);
    let users = log_lines(&log, "user");
    assert!(users[2].starts_with("user \"<shed-note>\\nShed stopped these background agents"), "{users:?}");
    assert!(users[2].contains("1. find where tabs are counted (Explore) — Find every place") && users[2].contains("2. check CI (general-purpose) — Look at the last CI run"), "{users:?}");
    assert_eq!(users[3], "user \"queued one\"");
    tree_until(&mut c, "forgotten once sent", |t| ai(t, tab).stopped_agents.is_empty() && ai(t, tab).queued.is_empty());
    entries_until(&mut c, tab, &mut entries, "Shed's note", |e| {
        e.iter().any(|x| matches!(x, Entry::Note(n) if n.kind == NoteKind::Shed && n.text == "Sent by Shed: start again the 2 background agents the spending limit stopped"))
    });
    assert!(!entries.iter().any(|e| matches!(e, Entry::User { text, .. } if text.contains("shed-note"))), "never as the user's words");

    // Not to start again by themselves: past the stop again, the agent
    // Claude started again is stopped and kept; letting go sends nothing
    // until Resume Agents.
    c.msg(ClientMsg::AiChange { tab, change: AiChange::ResumeAgents(Some(false)) });
    tree_until(&mut c, "setting off", |t| !ai(t, tab).resumes_agents());
    c.msg(ClientMsg::AiChange { tab, change: AiChange::Spend(None) });
    wait_for("stopped again", || log_lines(&log, "stop_task").iter().any(|l| l == "stop_task a-again"));
    tree_until(&mut c, "kept again", |t| ai(t, tab).held.is_some() && ai(t, tab).stopped_agents.len() == 1);
    c.msg(ClientMsg::AiChange { tab, change: AiChange::Spend(Some(SpendStop { five_hour: Some(90), week: None, pace: PaceStop::Off })) });
    tree_until(&mut c, "let go", |t| ai(t, tab).held.is_none());
    std::thread::sleep(std::time::Duration::from_millis(800));
    assert_eq!(log_lines(&log, "user").len(), 4, "nothing sent by itself");
    assert_eq!(ai(&c.tree, tab).stopped_agents.len(), 1);
    c.msg(ClientMsg::AiResumeAgents { tab, send: true });
    wait_for("sent on Resume Agents", || log_lines(&log, "user").len() == 5);
    assert!(log_lines(&log, "user")[4].starts_with("user \"<shed-note>"));
    tree_until(&mut c, "forgotten", |t| ai(t, tab).stopped_agents.is_empty());
    assert!(!log_lines(&log, "stop_task").iter().any(|l| l.contains("b-dev") || l.contains("w-logs")));
}

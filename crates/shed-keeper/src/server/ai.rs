//! AI tabs: a Claude Code process per tab, its stream of events made into
//! a conversation (`shed_ai::Transcript`) and relayed to windows.
//!
//! Claude Code runs with `--input-format stream-json --output-format
//! stream-json --permission-prompt-tool stdio`: prompts go in as JSON lines,
//! events come out as JSON lines, and asking to use a tool comes out as a
//! `control_request` that the user answers in the window. The process stays
//! up between turns and stops when its tab or bench closes.

use std::collections::HashMap;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};
use shed_ai::{State as AiState, Transcript};
use shed_model::{AiActivity, AiAway, AiTab, TabId, TabKind};
use shed_proto::{AiChange, AiImage, Frame, KeeperMsg};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::sync::{mpsc, oneshot};
use tracing::{info, warn};

use super::{ClientId, Keeper, State};

/// Now, in Unix seconds.
fn unix_now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Updates from a streaming answer are sent this often at most.
const FLUSH_EVERY: Duration = Duration::from_millis(40);
/// How often a background command's last line of output is read.
const OUTPUT_EVERY: Duration = Duration::from_secs(2);

const INIT_REQUEST: &str = "shed-init";
/// How many changes marked viewed, and explanations, an AI tab keeps.
const VIEWED_KEPT: usize = 2000;
const EXPLAINED_KEPT: usize = 500;
/// Questions asked aside (with their answers) kept per AI tab, all threads together.
const ASKED_KEPT: usize = 200;

/// A number no process of any tab had before.
fn next_generation() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// A conversation's process and what it said.
pub(super) struct AiRt {
    pub transcript: Transcript,
    /// Lines to Claude Code's stdin, while it runs.
    input: Option<mpsc::UnboundedSender<String>>,
    /// Which process events belong to; older ones are ignored. Numbered
    /// across the keeper (`next_generation`), not per tab: a tab's runtime is
    /// made anew when it opens another session, and a process stopped then
    /// must not pass for the new one.
    generation: u64,
    commands: Vec<shed_ai::Command>,
    models: Vec<shed_ai::Model>,
    /// Permission requests waiting, as Claude Code sent them.
    pending: HashMap<String, Value>,
    /// Dropping this stops the process.
    _kill: Option<oneshot::Sender<()>>,
    /// The folders, effort and fence the process was started with: a
    /// change needs a new one.
    started_with: StartKey,
    /// The fence got narrower since it started (access taken back, the
    /// fence turned on): it starts again as soon as Claude is idle, even
    /// with work going on in the background.
    narrowed: bool,
    next_request: u64,
    /// The end of what it wrote to stderr, to show if it fails.
    stderr: Arc<std::sync::Mutex<String>>,
    /// The next start goes back to this message of the session, as a new
    /// session (an earlier prompt was edited).
    resume_at: Option<String>,
    /// An edited prompt waiting for its files to be put back.
    editing: Option<Edit>,
    /// The process runs on a copy of a session (`--fork-session`): what
    /// to note of its new session once Claude Code names it.
    copy_of: Option<CopyOf>,
    /// A fork not started yet had an earlier message edited: its copy is
    /// still the fork of this session.
    fork_kept: Option<String>,
    /// The user said to go on over the spending stop (`AiAllowOver`): the
    /// turn they start next is not stopped for it (nor refused).
    allow_over: bool,
    /// The turn under way was stopped for the spending stop (the interrupt
    /// is on its way).
    spend_stopping: bool,
    /// The turn under way started by itself (a wake-up, a background task
    /// telling Claude something), not from a message.
    self_started: bool,
    /// Background agents asked to stop for the spending stop
    /// (`stop_task`), until it is known whether they did.
    agent_stops: Vec<AgentStop>,
    /// The spending stop's notices that name agents asked to stop, to say
    /// which would not.
    agent_notices: Vec<AgentNotice>,
    /// The user asked to start the stopped agents again (Resume Agents)
    /// while Claude was busy: the message goes once it is free.
    resume_asked: bool,
}

/// A background agent asked to stop (Claude Code's `stop_task`).
struct AgentStop {
    /// The control request's id.
    request: String,
    task: String,
    /// When (Unix seconds).
    asked: u64,
    /// Claude Code refused, saying why.
    refused: Option<String>,
}

/// What became of a background agent asked to stop.
#[derive(Clone, Debug, PartialEq)]
enum AgentOutcome {
    Asked,
    Stopped,
    /// It finished by itself meanwhile: nothing to start again.
    Finished,
    /// It did not stop: why.
    Failed(String),
}

/// A spending stop's notice that names the agents it stopped.
struct AgentNotice {
    /// Its entry in the conversation.
    entry: usize,
    /// What it says before the agents ("Stopped: …").
    head: String,
    /// The turn was stopped too ("Also stopped …").
    also: bool,
    /// Each agent: its task, its description, and what became of it.
    agents: Vec<(String, String, AgentOutcome)>,
}

impl AgentNotice {
    fn text(&self) -> String {
        let stopped: Vec<&str> = self.agents.iter().filter(|(.., o)| matches!(o, AgentOutcome::Asked | AgentOutcome::Stopped)).map(|(_, d, _)| d.as_str()).collect();
        let failed: Vec<(&str, &str)> = self.agents.iter().filter_map(|(_, d, o)| if let AgentOutcome::Failed(why) = o { Some((d.as_str(), why.as_str())) } else { None }).collect();
        let part = shed_ai::resume::notice_part(self.also, &stopped, &failed);
        if part.is_empty() { self.head.clone() } else { format!("{}. {part}", self.head) }
    }
}

/// How long a background agent asked to stop has to stop.
const AGENT_STOP_WAIT: u64 = 15;

/// Where a copy Claude Code makes comes from (`shed_ai::sessions::Origin`).
#[derive(Clone)]
struct CopyOf {
    /// The session resumed.
    from: String,
    /// A fork made on purpose (Fork, Duplicate Tab), of this session;
    /// else an earlier message edited.
    fork: Option<String>,
}

/// An edited prompt on its way: the files go back first, then the
/// conversation, then the new text goes out.
struct Edit {
    request: String,
    entry: usize,
    text: String,
    images: Vec<AiImage>,
    /// Sent once back there (an edit); not for a revert.
    send: bool,
}

impl AiRt {
    fn new(transcript: Transcript) -> Self {
        Self {
            transcript,
            input: None,
            generation: 0,
            commands: Vec::new(),
            models: Vec::new(),
            pending: HashMap::new(),
            _kill: None,
            started_with: StartKey::default(),
            narrowed: false,
            next_request: 0,
            stderr: Arc::default(),
            resume_at: None,
            editing: None,
            copy_of: None,
            fork_kept: None,
            allow_over: false,
            spend_stopping: false,
            self_started: false,
            agent_stops: Vec::new(),
            agent_notices: Vec::new(),
            resume_asked: false,
        }
    }

    fn write(&self, line: Value) -> bool {
        match &self.input {
            Some(tx) => tx.send(line.to_string()).is_ok(),
            None => false,
        }
    }

    fn control(&mut self, request: Value) -> bool {
        self.control_id(request).is_some()
    }

    /// Sends a control request; its id, if it went.
    fn control_id(&mut self, request: Value) -> Option<String> {
        self.next_request += 1;
        let id = format!("shed-{}", self.next_request);
        self.write(json!({"type": "control_request", "request_id": id, "request": request})).then_some(id)
    }

    /// Its process runs and has something going on: it is kept running
    /// when the tab shows another session.
    pub(super) fn has_work(&self) -> bool {
        self.input.is_some() && self.transcript.has_work()
    }

    /// Stops the process (if any); events still on their way are ignored.
    fn stop(&mut self) {
        self._kill = None;
        self.input = None;
        self.generation = next_generation();
        self.pending.clear();
        self.transcript.stopped();
    }
}

/// What Claude Code is started with that it cannot change while it runs:
/// the extra folders, the effort, and the fence (its settings and what
/// Claude is told of it).
type StartKey = (Vec<PathBuf>, Option<String>, String);

/// A fenced tab's start: the fence (as the hook reads it), Claude Code's
/// settings for it, and what Claude is told.
struct FenceStart {
    fence: shed_ai::fence::Fence,
    settings: Value,
    note: String,
}

/// A time as the clock here reads it: `15:30`, or `12 Nov 15:30` another day.
pub(super) fn clock(secs: u64) -> String {
    let local = |t: u64| {
        let t = t as libc::time_t;
        // SAFETY: localtime_r fills the struct from `t` and touches nothing else.
        let mut tm: libc::tm = unsafe { std::mem::zeroed() };
        unsafe { libc::localtime_r(&t, &mut tm) };
        tm
    };
    let (tm, today) = (local(secs), local(unix_now()));
    let time = format!("{:02}:{:02}", tm.tm_hour, tm.tm_min);
    if (tm.tm_year, tm.tm_yday) == (today.tm_year, today.tm_yday) {
        return time;
    }
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    format!("{} {} {time}", tm.tm_mday, MONTHS[tm.tm_mon.clamp(0, 11) as usize])
}

/// How long a grant lasts, as notices say it.
fn grant_span(g: &shed_model::AccessGrant) -> String {
    match g.until {
        Some(u) => format!("until {}", clock(u)),
        None if g.this_session => "for this conversation".into(),
        None => "until you take it back".into(),
    }
}

/// What changed in a tab's fence, for the conversation's notices: the
/// notices, whether the fence got narrower, and whether write access was
/// taken back (a turn under way stops for it).
fn fence_changes(old: &AiTab, new: &AiTab, default: bool, now: u64) -> (Vec<String>, bool, bool) {
    let (was, is) = (old.fence.unwrap_or(default), new.fence.unwrap_or(default));
    let mut notices = Vec::new();
    let mut narrowed = false;
    let mut write_gone = false;
    if was != is {
        if is {
            notices.push("Fence on: Claude Code starts again kept to this tab's folders, once this turn is over".to_string());
            narrowed = true;
        } else {
            notices.push("Fence off: Claude may read and change files anywhere you can, from its next start".to_string());
        }
    }
    for g in &new.grants {
        if !old.grants.iter().any(|o| o == g) {
            let what = if g.write { "read and change" } else { "read" };
            notices.push(format!("Access granted: Claude may {what} {} {}", g.path.display(), grant_span(g)));
        }
    }
    for g in &old.grants {
        if new.grants.iter().any(|n| n.path == g.path) {
            continue;
        }
        narrowed = true;
        write_gone |= g.write;
        if g.until.is_some_and(|u| u <= now) {
            notices.push(format!("Access over: {} (it was {})", g.path.display(), grant_span(g)));
        } else {
            notices.push(format!("Access taken back: {}", g.path.display()));
        }
    }
    (notices, narrowed, write_gone)
}

/// Puts shed.toml's `[ai] fence` and whether the sandbox can run here in
/// every AI tab (`fence_default`, `sandbox`), for clients to show; whether
/// any changed.
fn fence_defaults(st: &mut State) -> bool {
    let (default, sandbox) = (st.config.ai.fence, shed_ai::fence::sandbox_available());
    let mut changed = false;
    for t in st.tree.benches.iter_mut().flat_map(|b| &mut b.tabs) {
        if let TabKind::Ai(ai) = &mut t.kind
            && (ai.fence_default, ai.sandbox) != (default, sandbox)
        {
            (ai.fence_default, ai.sandbox) = (default, sandbox);
            changed = true;
        }
    }
    changed
}

/// The tab's extra folders or effort changed: Claude Code starts again
/// between turns even with work going on in the background, as before.
fn rt_folders_changed(old: &AiTab, new: &AiTab) -> bool {
    (&old.add_dirs, &old.effort) != (&new.add_dirs, &new.effort)
}

/// Steps of a running agent sent with each change of it: its latest only
/// (all of them go once it ends, and to a window opening the tab).
const LIVE_STEPS: usize = 12;

/// An entry changed in place, as it goes out: a running agent with its
/// latest steps, so its progress costs little each time.
fn glimpse(entry: &mut shed_ai::Entry) -> shed_ai::Entry {
    match entry {
        shed_ai::Entry::Tool(t) if t.run.as_ref().is_some_and(|r| r.running() && r.steps.len() > LIVE_STEPS) => {
            // Its steps set aside a moment, not to copy them all.
            let mut run = t.run.take().unwrap();
            let steps = std::mem::take(&mut run.steps);
            let over = steps.len() - LIVE_STEPS;
            let mut light = shed_ai::Tool { run: Some(run.clone()), ..t.clone() };
            if let Some(r) = light.run.as_mut() {
                r.steps = steps[over..].to_vec();
                r.skipped += over as u32;
            }
            run.steps = steps;
            t.run = Some(run);
            shed_ai::Entry::Tool(light)
        }
        other => other.clone(),
    }
}

/// Stops a conversation for the spending stop (`why`), unless the user
/// said to go on: the agents it left working in the background (they
/// spend; commands and watches do not, and go on) when the stop has just
/// started to hold (`fresh`) or a turn is under way, and that turn, as Stop
/// does. Says so in a notice. The agents asked to stop, if it did anything.
fn stop_for_limit(rt: &mut AiRt, why: &str, fresh: bool) -> Option<Vec<shed_model::StoppedAgent>> {
    if rt.allow_over || rt.input.is_none() {
        return None;
    }
    let turn = !rt.spend_stopping && rt.transcript.status.state != AiState::Idle;
    if !turn && !fresh {
        return None;
    }
    // The agents first: an interrupt may end them without a word.
    let agents = ask_agents_to_stop(rt);
    if !turn && agents.is_empty() {
        return None;
    }
    if turn {
        rt.spend_stopping = true;
        rt.control(json!({"subtype": "interrupt"}));
    }
    let head = if !turn {
        format!("Spending limit: {why}")
    } else if rt.self_started {
        format!("Held: {why}. Claude went on by itself (a wake-up, or background work that finished) and was stopped; send a message to go on")
    } else {
        format!("Stopped: {why}")
    };
    let notice = AgentNotice { entry: 0, head, also: turn, agents: agents.iter().map(|a| (a.task.clone(), a.description.clone(), AgentOutcome::Asked)).collect() };
    rt.transcript.notice(notice.text(), false);
    if !agents.is_empty() {
        let entry = rt.transcript.entries.len() - 1;
        rt.agent_notices.push(AgentNotice { entry, ..notice });
    }
    Some(agents)
}

/// Asks Claude Code to stop each agent the conversation left working in
/// the background (`stop_task`), those not asked already; them.
fn ask_agents_to_stop(rt: &mut AiRt) -> Vec<shed_model::StoppedAgent> {
    let session = rt.transcript.status.session.clone();
    let mut asked = Vec::new();
    for mut agent in shed_ai::resume::agents_to_stop(&rt.transcript) {
        if rt.agent_stops.iter().any(|s| s.task == agent.task) {
            continue;
        }
        let Some(request) = rt.control_id(json!({"subtype": "stop_task", "task_id": agent.task})) else { break };
        info!(task = %agent.task, description = %agent.description, "spending stop: asking Claude Code to stop a background agent");
        rt.agent_stops.push(AgentStop { request, task: agent.task.clone(), asked: unix_now(), refused: None });
        agent.session = session.clone();
        asked.push(agent);
    }
    asked
}

/// What became of the agents a conversation asked to stop, as far as it
/// is known now (their runs, Claude Code's answers, the time gone): those
/// newly known, and the notices that named them updated.
fn settle_agent_stops(rt: &mut AiRt, tab: TabId, now: u64) -> Vec<(String, AgentOutcome)> {
    if rt.agent_stops.is_empty() {
        return Vec::new();
    }
    let states: HashMap<String, shed_ai::RunState> = shed_ai::background_work(&rt.transcript.entries, &rt.transcript.status)
        .iter()
        .filter_map(|w| w.run.filter(|r| !r.task.is_empty()).map(|r| (r.task.clone(), r.state)))
        .collect();
    let mut known = Vec::new();
    rt.agent_stops.retain(|s| {
        let outcome = match states.get(&s.task) {
            Some(shed_ai::RunState::Running) => match &s.refused {
                Some(why) => AgentOutcome::Failed(why.clone()),
                None if now >= s.asked + AGENT_STOP_WAIT => AgentOutcome::Failed(format!("still running {AGENT_STOP_WAIT} s after Shed asked")),
                None => return true,
            },
            Some(shed_ai::RunState::Done) => AgentOutcome::Finished,
            // Stopped, failed, or gone with its process.
            _ => AgentOutcome::Stopped,
        };
        match &outcome {
            AgentOutcome::Failed(why) => warn!(%tab, task = %s.task, "spending stop: a background agent did not stop: {why}"),
            AgentOutcome::Finished => info!(%tab, task = %s.task, "spending stop: the background agent had finished"),
            _ => info!(%tab, task = %s.task, "spending stop: background agent stopped"),
        }
        known.push((s.task.clone(), outcome));
        false
    });
    for n in &mut rt.agent_notices {
        for (task, _, o) in &mut n.agents {
            if let Some((_, outcome)) = known.iter().find(|(t, _)| t == task) {
                *o = outcome.clone();
            }
        }
        let text = n.text();
        rt.transcript.set_notice(n.entry, text);
    }
    rt.agent_notices.retain(|n| n.agents.iter().any(|(.., o)| *o == AgentOutcome::Asked));
    known
}

/// Some of the tab's conversations still wait to know whether agents they
/// asked to stop did.
fn stops_pending(st: &State, tab: TabId) -> bool {
    st.ai.get(&tab).is_some_and(|rt| !rt.agent_stops.is_empty()) || st.ai_away.get(&tab).is_some_and(|rts| rts.iter().any(|rt| !rt.agent_stops.is_empty()))
}

/// The tab's spending stop holds, and the user has not said to go on.
fn held(st: &State, tab: TabId) -> bool {
    ai_tab(st, tab).is_some_and(|a| a.held.is_some()) && !st.ai.get(&tab).is_some_and(|rt| rt.allow_over)
}

pub(super) fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Claude in Chrome (the browser extension) for the AI tab connected to the
/// browser, or for none: Claude Code's own server for it (`claude
/// --claude-in-chrome-mcp`, what `--chrome` starts), added and taken away
/// while Claude Code runs. Unlike `mcp_toggle`, which Claude Code remembers
/// per folder in `~/.claude.json` (and so for the person's own `claude`
/// there too), a server set this way lasts only as long as the process. Each
/// server has its own connection to the extension, and so its own tab group.
fn browser_servers(on: bool) -> serde_json::Value {
    let servers = if on {
        json!({"claude-in-chrome": {"type": "stdio", "command": claude_program(), "args": ["--claude-in-chrome-mcp"]}})
    } else {
        json!({})
    };
    json!({"subtype": "mcp_set_servers", "servers": servers})
}

/// The `claude` program: on the PATH, else where its installer puts it (a
/// keeper started from the desktop may not have `~/.local/bin` on its PATH).
fn claude_program() -> PathBuf {
    shed_ai::aside::claude_program()
}

fn ai_tab(st: &State, tab: TabId) -> Option<AiTab> {
    st.tree.tab(tab).and_then(|t| t.ai_info()).cloned()
}

/// Where a conversation is, for the tab bar: its turn, or between turns,
/// the work it waits on in the background (while its process runs).
fn activity_of(rt: &AiRt) -> AiActivity {
    match rt.transcript.status.state {
        AiState::Idle if rt.input.is_some() => match rt.transcript.background_count() {
            0 => AiActivity::Idle,
            n => AiActivity::Background(n),
        },
        AiState::Idle => AiActivity::Idle,
        AiState::Working => AiActivity::Working,
        AiState::Waiting => AiActivity::Waiting,
    }
}

/// Puts the sessions a tab's Claude Code goes on with in the background in
/// the tree (the windows list them as working); whether that changed it.
fn ai_away_to_tree(st: &mut State, tab: TabId) -> bool {
    let away: Vec<AiAway> = st
        .ai_away
        .get(&tab)
        .into_iter()
        .flatten()
        .filter_map(|rt| {
            // Kept for something going on: between turns, that is
            // background work (an agent, a wake-up).
            let activity = match activity_of(rt) {
                AiActivity::Idle => AiActivity::Background(1),
                a => a,
            };
            Some(AiAway { session: rt.transcript.status.session.clone()?, activity })
        })
        .collect();
    match st.tree.tab_mut(tab).map(|t| &mut t.kind) {
        Some(TabKind::Ai(ai)) if ai.away != away => {
            ai.away = away;
            true
        }
        _ => false,
    }
}

impl State {
    /// The conversation process `generation` belongs to: the tab's shown
    /// one, or one it moved away from (`true` when shown).
    fn ai_of_process(&mut self, tab: TabId, generation: u64) -> Option<(&mut AiRt, bool)> {
        if self.ai.get(&tab).is_some_and(|rt| rt.generation == generation) {
            return self.ai.get_mut(&tab).map(|rt| (rt, true));
        }
        self.ai_away.get_mut(&tab)?.iter_mut().find(|rt| rt.generation == generation).map(|rt| (rt, false))
    }

    /// Every window (and link) client, which shows any bench's AI tab.
    fn send_windows(&self, msg: KeeperMsg) {
        let frame: Arc<[u8]> = Frame::Keeper(msg).encode().into();
        for c in self.clients.values().filter(|c| c.kind.follows_tree()) {
            let _ = c.tx.send(frame.clone());
        }
    }
}

impl Keeper {
    /// Where the pictures sent with prompts are kept, to show them again.
    fn picture_dir(&self) -> PathBuf {
        self.cfg.state_dir.join("ai-pictures")
    }

    /// Where fenced tabs' files are: the fence each one's hook reads, and
    /// Claude Code's settings. Under the state folder, hidden from Claude
    /// (in the home folder, and denied by the fence itself), never in the
    /// runtime folder, which may be a temporary one Claude can write in.
    /// Emptied as the keeper starts: grants never outlive it.
    pub(super) fn fence_dir(&self) -> PathBuf {
        self.cfg.state_dir.join("ai-fence")
    }

    /// A fenced tab's fence as it is now, with Claude Code's settings for
    /// it and what Claude is told; `None` when the tab is not fenced.
    fn fence_start(&self, st: &State, tab: TabId, ai: &AiTab, now: u64) -> Option<FenceStart> {
        if !ai.fence.unwrap_or(st.config.ai.fence) {
            return None;
        }
        use shed_ai::fence::{Fence, Inputs};
        let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| self.cfg.home.clone());
        let mut hidden = vec![self.fence_dir()];
        // Shed's runtime folder: the keeper's socket, the shells' files.
        hidden.extend(self.cfg.socket.parent().map(PathBuf::from));
        let cfg = &st.config.ai;
        let fence = Fence::of(&Inputs {
            folder: &ai.folder,
            add_dirs: &ai.add_dirs,
            grants: &ai.grants,
            write_also: &cfg.fence_write_also,
            read_also: &cfg.fence_read_also,
            home: &home,
            claude_dir: &shed_ai::sessions::claude_dir(),
            hidden: &hidden,
            temp: &shed_ai::fence::temp_dirs(),
            sandboxed: shed_ai::fence::sandbox_available(),
            now,
        });
        let state = self.fence_dir().join(format!("{tab}.json"));
        let mut inside = vec![ai.folder.clone()];
        inside.extend(ai.add_dirs.iter().cloned());
        // (No `shed` next to the keeper: the one on the PATH. Not there at
        // all, the hook fails, and Claude Code then refuses the call.)
        let shed = self.cfg.shed_bin.clone().unwrap_or_else(|| PathBuf::from("shed"));
        let hook = shed_ai::fence::hook_command(&shed, &state, &inside);
        let settings = shed_ai::fence::settings(&fence, &hook, &cfg.fence_domains, now);
        let note = shed_ai::fence::note(&fence, now, clock);
        Some(FenceStart { fence, settings, note })
    }

    /// The part of a start key the fence makes: Claude Code's settings and
    /// the grants Claude is told of (not the note's words, whose times read
    /// differently from one day to the next).
    fn fence_key(fence: &Option<FenceStart>) -> String {
        let Some(f) = fence else { return String::new() };
        let grants: Vec<_> = f.fence.roots.iter().filter(|r| r.kind == shed_ai::fence::RootKind::Grant).map(|r| (&r.path, r.level, r.until)).collect();
        format!("{}\n{grants:?}", f.settings)
    }

    /// What Claude Code would be started with for the tab now.
    fn start_key(&self, st: &State, tab: TabId) -> Option<StartKey> {
        let ai = ai_tab(st, tab)?;
        let fence = self.fence_start(st, tab, &ai, unix_now());
        Some((ai.add_dirs.clone(), ai.effort.clone(), Self::fence_key(&fence)))
    }

    /// Writes a tab's fence for its hook (at once: a grant given or taken
    /// back holds for the file tools from now on) and, as it starts,
    /// Claude Code's settings; the settings' file.
    fn write_fence(&self, tab: TabId, fence: &shed_ai::fence::Fence, settings: Option<&Value>) -> std::io::Result<PathBuf> {
        let dir = self.fence_dir();
        std::fs::create_dir_all(&dir)?;
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
        }
        let text = serde_json::to_string_pretty(fence).map_err(std::io::Error::other)?;
        shed_model::paths::write_whole(&dir.join(format!("{tab}.json")), text)?;
        let file = dir.join(format!("{tab}-settings.json"));
        if let Some(settings) = settings {
            let text = serde_json::to_string_pretty(settings).map_err(std::io::Error::other)?;
            shed_model::paths::write_whole(&file, text)?;
        }
        Ok(file)
    }

    /// Claude Code starts again (with the next message) when what it runs
    /// with changed: between turns only, and while work goes on in the
    /// background only when the fence got narrower or `force` (folders,
    /// effort). Whether it was stopped.
    fn ai_restart_if_due(&self, st: &mut State, tab: TabId, force: bool) -> bool {
        // (Cheap things first: this runs on every change of a tab.)
        let due = |rt: &AiRt| rt.input.is_some() && rt.transcript.status.state == AiState::Idle && (rt.narrowed || force || !rt.transcript.has_work());
        if !st.ai.get(&tab).is_some_and(due) {
            return false;
        }
        let Some(wanted) = self.start_key(st, tab) else { return false };
        let Some(rt) = st.ai.get_mut(&tab) else { return false };
        if rt.started_with == wanted {
            return false;
        }
        info!(%tab, narrowed = rt.narrowed, "Claude Code starts again with its new folders, effort or fence");
        rt.stop();
        true
    }

    /// Gives a fenced tab access to `path` beyond its fence, for a while
    /// (`AiChange::Grant`): the path made absolute and resolved, at most
    /// `AiTab::GRANTS_MAX` at a time, the same path's grant replaced.
    pub(super) fn ai_grant(&self, client: ClientId, tab: TabId, path: PathBuf, write: bool, duration: shed_model::GrantFor) {
        let path = shed_save::expand_home(&path.to_string_lossy());
        let err = |e: String| self.lock().send(client, KeeperMsg::Error(e));
        if !path.is_absolute() || !path.exists() {
            return err(format!("{} is not there", path.display()));
        }
        let path = shed_ai::fence::lenient(&path);
        let now = unix_now();
        {
            let st = self.lock();
            let Some(ai) = ai_tab(&st, tab) else { return };
            if !ai.fence.unwrap_or(st.config.ai.fence) {
                return st.send(client, KeeperMsg::Error("This tab is not fenced: Claude can already go anywhere you can".into()));
            }
            if !ai.grants.iter().any(|g| g.path == path) && ai.active_grants(now).count() >= AiTab::GRANTS_MAX {
                return st.send(client, KeeperMsg::Error(format!("At most {} grants at a time: take one back first", AiTab::GRANTS_MAX)));
            }
        }
        let (until, this_session) = match duration {
            // (A day at most: longer is "until you take it back".)
            shed_model::GrantFor::Minutes(m) => (Some(now + u64::from(m.clamp(1, 24 * 60)) * 60), false),
            shed_model::GrantFor::Session => (None, true),
            shed_model::GrantFor::UntilRevoked => (None, false),
        };
        info!(%tab, path = %path.display(), write, ?until, this_session, "access granted beyond the fence");
        let grant = shed_model::AccessGrant { path, write, until, this_session, at: now };
        self.ai_edit_tab(tab, |ai| {
            ai.grants.retain(|g| g.path != grant.path && g.active(now));
            ai.grants.push(grant);
        });
    }

    /// A tab's conversation as its saved session has it (a new one if none).
    /// A fork not started yet reads the session it copies, as no session of
    /// its own.
    fn read_transcript(ai: &AiTab, picture_dir: PathBuf) -> Transcript {
        let fork = ai.session.is_none().then_some(ai.fork_of.as_deref()).flatten();
        let mut t = ai.session.as_deref().or(fork).and_then(|id| shed_ai::load_session(&ai.folder, id, Some(picture_dir.clone()))).unwrap_or_else(|| {
            let mut t = Transcript::new(&ai.folder.to_string_lossy());
            t.picture_dir = Some(picture_dir);
            t
        });
        if fork.is_some() {
            t.status.session = None;
            t.notice("A fork of this session: what you send next goes to a copy of it, as a new session (this one stays as it is)", false);
        }
        t
    }

    /// The tab's conversation, made (from its saved session, if any) the first time.
    fn ai_rt<'a>(&self, st: &'a mut State, tab: TabId) -> Option<&'a mut AiRt> {
        if !st.ai.contains_key(&tab) {
            let ai = ai_tab(st, tab)?;
            st.ai.insert(tab, AiRt::new(Self::read_transcript(&ai, self.picture_dir())));
        }
        st.ai.get_mut(&tab)
    }

    /// Reads a tab's session off the keeper's lock (with its sub-agents' files
    /// it can take a while), then `then` with the lock, if the tab still
    /// shows that session: with what was read, or none when something read
    /// it meanwhile (that stays).
    fn ai_load(self: &Arc<Self>, tab: TabId, ai: AiTab, then: impl FnOnce(&Keeper, &mut State, Option<Transcript>) + Send + 'static) {
        let keeper = self.clone();
        let dir = self.picture_dir();
        tokio::task::spawn_blocking(move || {
            let transcript = Self::read_transcript(&ai, dir);
            let mut st = keeper.lock();
            if ai_tab(&st, tab).is_none_or(|now| (&now.session, &now.fork_of) != (&ai.session, &ai.fork_of)) {
                return;
            }
            // (Read meanwhile, for another window or a prompt: kept as it is.)
            let fresh = (!st.ai.contains_key(&tab)).then_some(transcript);
            then(&keeper, &mut st, fresh);
        });
    }

    /// A window opened the tab: it gets the whole conversation and what
    /// Claude Code offers (once read, when it is not yet).
    pub(super) fn ai_watch(self: &Arc<Self>, client: ClientId, tab: TabId) {
        let mut st = self.lock();
        // (A new tab learns shed.toml's spending stop, and whether it holds.)
        self.ai_check_spend(&mut st);
        if !st.ai.contains_key(&tab) {
            let Some(ai) = ai_tab(&st, tab) else { return };
            drop(st);
            return self.ai_load(tab, ai, move |keeper, st, transcript| {
                if let Some(transcript) = transcript {
                    st.ai.insert(tab, AiRt::new(transcript));
                }
                keeper.ai_send_watched(st, client, tab);
            });
        }
        self.ai_send_watched(&mut st, client, tab);
    }

    fn ai_send_watched(&self, st: &mut State, client: ClientId, tab: TabId) {
        let Some(rt) = st.ai.get(&tab) else { return };
        let update = KeeperMsg::AiUpdate { tab, from: 0, entries: rt.transcript.entries.clone(), status: rt.transcript.status.clone() };
        let info = (!rt.commands.is_empty()).then(|| KeeperMsg::AiInfo { tab, commands: rt.commands.clone(), models: rt.models.clone() });
        st.send(client, update);
        if let Some(info) = info {
            st.send(client, info);
        }
        if let Some(limits) = st.ai_limits {
            st.send(client, KeeperMsg::AiLimits(limits));
        }
    }

    pub(super) fn ai_start(self: &Arc<Self>, client: ClientId, tab: TabId) {
        let mut st = self.lock();
        if self.ai_rt(&mut st, tab).is_none() || st.ai[&tab].input.is_some() {
            return;
        }
        if let Err(e) = self.ai_spawn(&mut st, tab) {
            st.send(client, KeeperMsg::Error(format!("cannot start Claude Code: {e}")));
        }
    }

    pub(super) fn ai_send(self: &Arc<Self>, client: ClientId, tab: TabId, text: String, images: Vec<AiImage>) {
        let mut st = self.lock();
        // What the prompt kept is this message (or the start of it, saved
        // before the last keys): sent now, it is not unsent any more, and must
        // not come back into the prompt after a restart, whichever client
        // sent it.
        if let Some(t) = st.tree.tab_mut(tab)
            && let TabKind::Ai(ai) = &mut t.kind
            && !ai.unsent.trim().is_empty()
            && text.trim_start().starts_with(ai.unsent.trim())
        {
            ai.unsent.clear();
            st.broadcast_tree();
            self.save_soon.notify_one();
        }
        // Claude is busy: the message waits its turn, kept with the tab (and
        // its pictures as files), and goes when a turn ends.
        let busy = self.ai_rt(&mut st, tab).is_some_and(|rt| rt.transcript.status.state != AiState::Idle);
        // Over the spending stop: it waits too (windows and apps ask first,
        // and say to go on with `AiAllowOver`).
        let over = !busy && held(&st, tab);
        if busy || over {
            let dir = self.picture_dir();
            let pictures = images.iter().filter_map(|i| shed_ai::keep_picture_in(&dir, &i.media_type, &i.data)).collect();
            self.change_queue(&mut st, tab, |q| q.push(shed_model::Queued { text, pictures }));
            if over {
                let why = ai_tab(&st, tab).and_then(|a| a.held).unwrap_or_default();
                st.send(client, KeeperMsg::Error(format!("Over your spending limit ({why}): the message waits in the queue until usage is back under it; Send Now there sends it anyway")));
            }
            return;
        }
        self.ai_send_locked(&mut st, client, tab, text, images);
        drop(st);
        self.ai_dirty.notify_one();
    }

    /// Changes a tab's queue, in the tree (windows show it) and saved.
    fn change_queue(&self, st: &mut State, tab: TabId, change: impl FnOnce(&mut Vec<shed_model::Queued>)) {
        if let Some(t) = st.tree.tab_mut(tab)
            && let TabKind::Ai(ai) = &mut t.kind
        {
            change(&mut ai.queued);
            st.broadcast_tree();
            self.save_soon.notify_one();
        }
    }

    /// Sends the first queued message, if there is one.
    fn send_next_queued(self: &Arc<Self>, st: &mut State, tab: TabId) {
        let Some(next) = ai_tab(st, tab).and_then(|a| a.queued.first().cloned()) else { return };
        self.change_queue(st, tab, |q| {
            q.remove(0);
        });
        self.send_queued(st, tab, next);
    }

    /// Sends a queued message, its pictures read back from their files.
    fn send_queued(self: &Arc<Self>, st: &mut State, tab: TabId, queued: shed_model::Queued) {
        let images = queued
            .pictures
            .iter()
            .filter_map(|p| {
                let data = std::fs::read(p).ok()?;
                let ext = std::path::Path::new(p).extension().and_then(|e| e.to_str()).unwrap_or("png").to_lowercase();
                let media_type = match ext.as_str() {
                    "jpg" | "jpeg" => "image/jpeg",
                    "gif" => "image/gif",
                    "webp" => "image/webp",
                    _ => "image/png",
                };
                Some(AiImage { media_type: media_type.into(), data })
            })
            .collect();
        // No window asked: errors starting it go to the notice.
        self.ai_send_locked(st, u64::MAX, tab, queued.text, images);
    }

    /// A queued message sent now, or taken out of the queue.
    pub(super) fn ai_queued(self: &Arc<Self>, client: ClientId, tab: TabId, index: usize, text: String, send: bool) {
        let mut st = self.lock();
        let Some(item) = ai_tab(&st, tab).and_then(|a| a.queued.get(index).cloned()).filter(|q| q.text == text) else { return };
        let busy = st.ai.get(&tab).is_some_and(|rt| rt.transcript.status.state != AiState::Idle);
        if send && !busy && held(&st, tab) {
            return st.send(client, KeeperMsg::Error("Over your spending limit: say to send it anyway first".into()));
        }
        self.change_queue(&mut st, tab, |q| {
            let item = q.remove(index);
            // Asked to go now while Claude is busy: it goes next.
            if send && busy {
                q.insert(0, item);
            }
        });
        if send && !busy {
            self.send_queued(&mut st, tab, item);
        }
        drop(st);
        self.ai_dirty.notify_one();
    }

    fn ai_send_locked(self: &Arc<Self>, st: &mut State, client: ClientId, tab: TabId, text: String, images: Vec<AiImage>) {
        self.ai_send_as(st, client, tab, text, images, false);
    }

    /// Sends a message to Claude: the user's, or one of Shed's own (`by_shed`,
    /// shown as a note of Shed's).
    fn ai_send_as(self: &Arc<Self>, st: &mut State, client: ClientId, tab: TabId, text: String, images: Vec<AiImage>, by_shed: bool) {
        if self.ai_rt(st, tab).is_none() {
            return;
        }
        // A message starts a turn: Claude Code first starts again if what it
        // runs with changed (and nothing in the background holds it).
        self.ai_restart_if_due(st, tab, false);
        if st.ai[&tab].input.is_none()
            && let Err(e) = self.ai_spawn(st, tab)
        {
            st.send(client, KeeperMsg::Error(format!("cannot start Claude Code: {e}")));
            return;
        }
        let content = if images.is_empty() {
            json!(text)
        } else {
            use base64::Engine;
            let mut blocks: Vec<Value> = images
                .iter()
                .map(|i| json!({"type": "image", "source": {"type": "base64", "media_type": i.media_type, "data": base64::engine::general_purpose::STANDARD.encode(&i.data)}}))
                .collect();
            blocks.push(json!({"type": "text", "text": text}));
            Value::Array(blocks)
        };
        // Our own id for the message, kept in Claude Code's record: going
        // back to it and putting files back both need it.
        let uuid = uuid::Uuid::new_v4().to_string();
        let pictures: Vec<(String, Vec<u8>)> = images.iter().map(|i| (i.media_type.clone(), i.data.clone())).collect();
        // The repositories as the turn begins, for the review: started
        // first, off the lock; the message does not wait for it.
        let at = now();
        let folder = st.tree.tab(tab).and_then(|t| t.ai_info()).map(|a| a.folder.clone()).unwrap_or_default();
        let rt = &st.ai[&tab];
        let touched = shed_ai::touched::touched_in(&rt.transcript.entries, &folder);
        let first = !by_shed && !rt.transcript.entries.iter().any(|e| matches!(e, shed_ai::Entry::User { .. }));
        let session = rt.transcript.status.session.clone().unwrap_or_default();
        let turn = shed_model::TurnSnapshot { at, uuid: uuid.clone(), session, prompt: !by_shed, first, ..Default::default() };
        self.ai_snapshot(st, tab, turn, touched);
        let rt = st.ai.get_mut(&tab).unwrap();
        if by_shed {
            rt.transcript.sent_by_shed(&text, at, Some(uuid.clone()));
        } else {
            rt.transcript.user(&text, &pictures, at, Some(uuid.clone()));
        }
        rt.write(json!({"type": "user", "uuid": uuid, "message": {"role": "user", "content": content}}));
    }

    /// Sends an earlier prompt again, changed: the files Claude changed
    /// since it go back (if Claude Code kept them), then the conversation
    /// goes back to before it (as a new session, the old one is kept), and
    /// the new text goes out.
    pub(super) fn ai_edit(self: &Arc<Self>, client: ClientId, tab: TabId, entry: usize, text: String, images: Vec<AiImage>) {
        {
            let st = self.lock();
            if held(&st, tab) {
                return st.send(client, KeeperMsg::Error("Over your spending limit: say to send it anyway first".into()));
            }
        }
        self.ai_go_back(client, tab, Edit { request: String::new(), entry, text, images, send: true }, true);
    }

    /// Goes back to before a message, sending nothing; with `files`, the
    /// files Claude changed since go back too.
    pub(super) fn ai_revert(self: &Arc<Self>, client: ClientId, tab: TabId, entry: usize, files: bool) {
        self.ai_go_back(client, tab, Edit { request: String::new(), entry, text: String::new(), images: Vec::new(), send: false }, files);
    }

    fn ai_go_back(self: &Arc<Self>, client: ClientId, tab: TabId, edit: Edit, files: bool) {
        let entry = edit.entry;
        let mut st = self.lock();
        let Some(rt) = self.ai_rt(&mut st, tab) else { return };
        if rt.transcript.status.state != AiState::Idle || rt.editing.is_some() {
            st.send(client, KeeperMsg::Error("Claude is still working: stop it first".into()));
            return;
        }
        let Some(mark) = rt.transcript.prompt_mark(entry).cloned() else {
            st.send(client, KeeperMsg::Error("cannot go back to this message: Claude Code's record of it is not known".into()));
            return;
        };
        // The conversation only: no files to ask Claude Code about.
        if !files {
            drop(st);
            self.ai_edit_go_back(tab, edit, None);
            return;
        }
        if rt.input.is_none()
            && let Err(e) = self.ai_spawn(&mut st, tab)
        {
            st.send(client, KeeperMsg::Error(format!("cannot start Claude Code: {e}")));
            return;
        }
        let rt = st.ai.get_mut(&tab).unwrap();
        let uuid = mark.uuid.clone().unwrap_or_default();
        match rt.control_id(json!({"subtype": "rewind_files", "user_message_id": uuid})) {
            Some(request) => rt.editing = Some(Edit { request, ..edit }),
            None => {
                drop(st);
                self.ai_edit_go_back(tab, edit, Some("Claude Code is not running".into()));
            }
        }
    }

    /// The files are back (or could not be): the conversation goes back
    /// and the new text goes out.
    fn ai_edit_go_back(self: &Arc<Self>, tab: TabId, edit: Edit, files_problem: Option<String>) {
        let mut st = self.lock();
        let unstarted_fork = ai_tab(&st, tab).and_then(|a| if a.session.is_none() { a.fork_of } else { None });
        let Some(rt) = st.ai.get_mut(&tab) else { return };
        let Some(mark) = rt.transcript.prompt_mark(edit.entry).cloned() else { return };
        rt.stop();
        rt.transcript.truncate(edit.entry);
        // An edit (or a revert with files) asked for the files; a revert of
        // the conversation only did not.
        let files_asked = edit.send || !edit.request.is_empty() || files_problem.is_some();
        match files_problem {
            None if files_asked => rt.transcript.notice("Went back to before this message; the files Claude changed since are as they were", false),
            None => rt.transcript.notice("Went back to before this message; the files are as they are now", false),
            Some(why) => rt.transcript.notice(format!("Went back to before this message; files not put back: {why}"), true),
        }
        // The session goes on from the message before (a new session that
        // starts as a copy); before the first message, a new one starts.
        rt.resume_at = mark.before.clone();
        // A fork not started yet stays a fork of its session; before the
        // first message, it is a new conversation.
        rt.fork_kept = mark.before.as_ref().and(unstarted_fork);
        // A conversation read from several files: the message to go on from
        // is in an earlier one, which is resumed instead.
        let switch_to = mark.before.as_ref().and(mark.session.clone()).filter(|p| rt.transcript.status.session.as_ref() != Some(p));
        if let Some(part) = &switch_to {
            rt.transcript.status.session = Some(part.clone());
        }
        if mark.before.is_none() {
            rt.transcript.status.session = None;
            if let Some(t) = st.tree.tab_mut(tab)
                && let TabKind::Ai(ai) = &mut t.kind
            {
                // Back to before the first message: a new session, its
                // drafts kept with it, as a draft session.
                ai.fork_of = None;
                if let Some(old) = ai.session.take()
                    && ai.drafts.iter().any(|d| d.session == old)
                {
                    let key = AiTab::new_draft_key();
                    ai.move_drafts(&old, &key);
                    ai.draft_session = Some(key);
                }
            }
            st.broadcast_tree();
        }
        if let Some(part) = switch_to {
            if let Some(t) = st.tree.tab_mut(tab)
                && let TabKind::Ai(ai) = &mut t.kind
                && let Some(old) = ai.session.replace(part.clone())
            {
                ai.move_drafts(&old, &part);
            }
            if let Some(TabKind::Ai(ai)) = st.tree.tab_mut(tab).map(|t| &mut t.kind) {
                ai.fork_of = None;
            }
            st.broadcast_tree();
        }
        // No window asked: errors starting it again go to the notice. A
        // revert sends nothing: the next prompt goes on from here.
        if edit.send {
            let client: ClientId = u64::MAX;
            self.ai_send_locked(&mut st, client, tab, edit.text, edit.images);
        }
        drop(st);
        self.save_soon.notify_one();
        self.ai_dirty.notify_one();
    }

    /// Starts Claude Code for a tab, continuing its session if it has one.
    fn ai_spawn(self: &Arc<Self>, st: &mut State, tab: TabId) -> std::io::Result<()> {
        let ai = ai_tab(st, tab).ok_or_else(|| std::io::Error::other("no such AI tab"))?;
        let mut cmd = tokio::process::Command::new(claude_program());
        cmd.args(["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose", "--include-partial-messages"]);
        cmd.args(["--permission-prompt-tool", "stdio"]);
        // Lets the tab switch to Full Auto (bypassPermissions) later; it
        // does not turn it on.
        cmd.arg("--allow-dangerously-skip-permissions");
        let resume_at = st.ai.get_mut(&tab).and_then(|rt| rt.resume_at.take());
        // A fork not started yet goes on from a copy of the session it forks.
        let fork = ai.session.is_none().then_some(ai.fork_of.as_ref()).flatten();
        let mut copy_from = None;
        if let Some(s) = ai.session.as_ref().or(fork) {
            cmd.args(["--resume", s]);
            if let Some(at) = &resume_at {
                cmd.args(["--resume-session-at", at]);
            }
            if resume_at.is_some() || fork.is_some() {
                cmd.arg("--fork-session");
                copy_from = Some(s.clone());
            }
        }
        // Claude Code keeps what files were before each prompt, so an
        // edited prompt can put them back.
        cmd.env("CLAUDE_CODE_ENABLE_SDK_FILE_CHECKPOINTING", "true");
        if let Some(m) = &ai.model {
            cmd.args(["--model", m]);
        }
        if !ai.mode.is_empty() && ai.mode != "default" {
            cmd.args(["--permission-mode", &ai.mode]);
        }
        if let Some(e) = &ai.effort {
            cmd.args(["--effort", e]);
        }
        for dir in ai.add_dirs.iter().filter(|d| d.is_dir()) {
            cmd.arg("--add-dir").arg(dir);
        }
        // Claude in Chrome only as Shed adds it (`browser_servers`), for the
        // one tab connected to the browser, even where it is on by default.
        cmd.arg("--no-chrome");
        // Fenced: Claude Code's settings for it (the sandbox, the hook) and
        // what Claude is told; folders granted for writing work as added
        // ones, so Claude Code's own permissions let it change them.
        let now = unix_now();
        let fence = self.fence_start(st, tab, &ai, now);
        if let Some(f) = &fence {
            let settings = self.write_fence(tab, &f.fence, Some(&f.settings))?;
            cmd.arg("--settings").arg(settings);
            cmd.arg("--append-system-prompt").arg(&f.note);
            for g in ai.active_grants(now).filter(|g| g.write && g.path.is_dir()) {
                cmd.arg("--add-dir").arg(&g.path);
            }
        }
        cmd.current_dir(&ai.folder).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
        let mut child = cmd.spawn()?;
        info!(?tab, folder = %ai.folder.display(), fenced = fence.is_some(), "Claude Code started");
        let mut stdin = child.stdin.take().unwrap();
        let stdout = child.stdout.take().unwrap();
        let mut stderr = child.stderr.take().unwrap();

        let (tx, mut rx) = mpsc::unbounded_channel::<String>();
        let (kill_tx, kill_rx) = oneshot::channel::<()>();
        let rt = st.ai.get_mut(&tab).unwrap();
        rt.generation = next_generation();
        let generation = rt.generation;
        rt.input = Some(tx);
        rt._kill = Some(kill_tx);
        rt.started_with = (ai.add_dirs.clone(), ai.effort.clone(), Self::fence_key(&fence));
        rt.narrowed = false;
        // A fork (or an edit of one not started yet) is noted as one.
        let fork_kept = rt.fork_kept.take();
        rt.copy_of = copy_from.map(|from| CopyOf { from, fork: fork.cloned().or(fork_kept) });
        rt.write(json!({"type": "control_request", "request_id": INIT_REQUEST, "request": {"subtype": "initialize"}}));
        if ai.browser {
            rt.control(browser_servers(true));
        }
        let tail = rt.stderr.clone();
        tail.lock().unwrap().clear();

        tokio::spawn(async move {
            while let Some(line) = rx.recv().await {
                if stdin.write_all(line.as_bytes()).await.is_err() || stdin.write_all(b"\n").await.is_err() || stdin.flush().await.is_err() {
                    break;
                }
            }
        });
        tokio::spawn(async move {
            let mut buf = vec![0u8; 4096];
            while let Ok(n) = stderr.read(&mut buf).await {
                if n == 0 {
                    break;
                }
                let mut t = tail.lock().unwrap();
                t.push_str(&String::from_utf8_lossy(&buf[..n]));
                if t.len() > 4000 {
                    let cut = t.len() - 2000;
                    let cut = (cut..t.len()).find(|i| t.is_char_boundary(*i)).unwrap_or(t.len());
                    t.drain(..cut);
                }
            }
        });
        let keeper = self.clone();
        tokio::spawn(async move {
            let mut lines = BufReader::new(stdout).lines();
            let mut kill_rx = kill_rx;
            loop {
                tokio::select! {
                    line = lines.next_line() => match line {
                        Ok(Some(line)) => keeper.ai_event(tab, generation, &line),
                        _ => break,
                    },
                    // The tab went, or the process is to be replaced.
                    _ = &mut kill_rx => {
                        let _ = child.kill().await;
                        return;
                    }
                }
            }
            let status = child.wait().await.ok();
            keeper.ai_exited(tab, generation, status);
        });
        Ok(())
    }

    /// One line of Claude Code's output.
    fn ai_event(self: &Arc<Self>, tab: TabId, generation: u64, line: &str) {
        let Ok(v) = serde_json::from_str::<Value>(line) else { return };
        let mut st = self.lock();
        let Some((rt, shown)) = st.ai_of_process(tab, generation) else { return };
        let kind = v.get("type").and_then(Value::as_str).unwrap_or("");
        if kind == "control_response" {
            let response = &v["response"];
            let id = response.get("request_id").and_then(Value::as_str);
            // Claude Code's answer to `stop_task`: refused, it says why; done,
            // the agent's run says it stopped (or the wait runs out).
            if let Some(stop) = rt.agent_stops.iter_mut().find(|s| Some(s.request.as_str()) == id) {
                if response.get("subtype").and_then(Value::as_str) == Some("error") {
                    let why = response.get("error").and_then(Value::as_str).unwrap_or("Claude Code refused").to_string();
                    warn!(?tab, task = %stop.task, "stop_task refused: {why}");
                    stop.refused = Some(why);
                }
                self.ai_settle_stops(&mut st, tab);
                drop(st);
                return self.ai_dirty.notify_one();
            }
            if let Some(edit) = rt.editing.take_if(|e| Some(e.request.as_str()) == id) {
                let reply = response.get("response");
                let problem = if response.get("subtype").and_then(Value::as_str) == Some("error") {
                    Some(response.get("error").and_then(Value::as_str).unwrap_or("Claude Code refused").to_string())
                } else if reply.and_then(|r| r.get("canRewind")).and_then(Value::as_bool) == Some(false) {
                    Some(reply.and_then(|r| r.get("error")).and_then(Value::as_str).unwrap_or("Claude Code kept no copy").to_string())
                } else {
                    None
                };
                drop(st);
                let keeper = self.clone();
                // Not under this lock: it stops this very process.
                tokio::spawn(async move { keeper.ai_edit_go_back(tab, edit, problem) });
                return;
            }
            if response.get("request_id").and_then(Value::as_str) == Some(INIT_REQUEST)
                && let Some(reply) = response.get("response")
            {
                let (commands, models) = shed_ai::parse_initialize(reply);
                rt.commands = commands.clone();
                rt.models = models.clone();
                if shown {
                    st.send_windows(KeeperMsg::AiInfo { tab, commands, models });
                }
            }
            return;
        }
        if kind == "control_request"
            && let (Some(id), Some(req)) = (v.get("request_id").and_then(Value::as_str), v.get("request"))
        {
            rt.pending.insert(id.to_string(), req.clone());
        }
        // Live events carry no time: they happened now.
        rt.transcript.clock = now();
        let was_busy = rt.transcript.status.state != AiState::Idle;
        let limits = rt.transcript.apply(&v);
        let busy = rt.transcript.status.state != AiState::Idle;
        // A turn no message started: a wake-up, background work telling Claude.
        let by_itself = !was_busy && busy;
        if by_itself {
            rt.self_started = true;
        }
        // (Its session, to take the turn's snapshot once done here.)
        let woke = by_itself.then(|| rt.transcript.status.session.clone().unwrap_or_default());
        if !busy {
            rt.self_started = false;
            rt.spend_stopping = false;
        }
        let turn_ended = was_busy && !busy && kind == "result";
        // (The queue is the shown session's.) Over the spending stop it
        // waits: the user's go-ahead was for the turn that ended.
        let stops = !rt.agent_stops.is_empty();
        if stops {
            self.ai_settle_stops(&mut st, tab);
        }
        if turn_ended && shown {
            if let Some(rt) = st.ai.get_mut(&tab) {
                rt.allow_over = false;
            }
            // Between turns: what changed meanwhile (a grant, the fence,
            // folders) takes effect with a new start.
            self.ai_restart_if_due(&mut st, tab, false);
            if !held(&st, tab) {
                self.send_next_waiting(&mut st, tab);
            }
        }
        if let Some(mut limits) = limits {
            limits.seen = now();
            st.ai_limits = Some(limits);
            st.send_windows(KeeperMsg::AiLimits(limits));
            // Kept for after a restart, until a Claude Code reports again.
            let file = self.cfg.state_dir.join("ai-limits.json");
            if let Ok(text) = serde_json::to_string(&limits) {
                let _ = shed_model::paths::write_whole(&file, text);
            }
        }
        // New usage, or a turn that started by itself: the spending stops.
        if limits.is_some() || by_itself {
            self.ai_check_spend(&mut st);
        }
        // A turn that started by itself: the repositories as it begins, for
        // the review, as for a message.
        if let Some(session) = woke {
            let folder = st.tree.tab(tab).and_then(|t| t.ai_info()).map(|a| a.folder.clone()).unwrap_or_default();
            if let Some((rt, _)) = st.ai_of_process(tab, generation) {
                let touched = shed_ai::touched::touched_in(&rt.transcript.entries, &folder);
                let turn = shed_model::TurnSnapshot { at: now(), session, ..Default::default() };
                self.ai_snapshot(&mut st, tab, turn, touched);
            }
        }
        drop(st);
        self.ai_dirty.notify_one();
    }

    /// The user said to go on over the tab's spending stop.
    pub(super) fn ai_allow_over(&self, tab: TabId) {
        let mut st = self.lock();
        if let Some(rt) = self.ai_rt(&mut st, tab) {
            rt.allow_over = true;
        }
    }

    /// Every AI tab's spending stop against the usage limits as Claude Code
    /// last reported them: holds (`AiTab::held`) and stops the turns under
    /// way (shown or going on in the background) where usage is past it,
    /// and, as it starts to hold or stops a turn, the agents Claude left
    /// working in the background (kept on the tab, `stopped_agents`, to
    /// start again); lets go where it is not past any more (a window reset,
    /// the stop raised or taken off), sending what waited: the message
    /// about those agents first, then the queue.
    pub(super) fn ai_check_spend(self: &Arc<Self>, st: &mut State) {
        let now = unix_now();
        let limits = st.ai_limits;
        let default = st.config.ai.spend();
        let resume_default = st.config.ai.stop_resume_agents;
        let mut tree_changed = fence_defaults(st);
        let mut holds = Vec::new();
        let mut freed = Vec::new();
        let mut waiting = Vec::new();
        for t in st.tree.benches.iter_mut().flat_map(|b| &mut b.tabs) {
            let TabKind::Ai(ai) = &mut t.kind else { continue };
            if ai.spend_default != default || ai.resume_agents_default != resume_default {
                ai.spend_default = default;
                ai.resume_agents_default = resume_default;
                tree_changed = true;
            }
            let why = shed_ai::spend::over(limits.as_ref(), &ai.spend_stop(), now);
            let fresh = ai.held.is_none() && why.is_some();
            if ai.held != why {
                match &why {
                    Some(why) => info!(tab = %t.id, "spending stop holds: {why}"),
                    None => {
                        info!(tab = %t.id, "spending stop lets go");
                        freed.push(t.id);
                    }
                }
                ai.held = why.clone();
                tree_changed = true;
            }
            match why {
                Some(why) => holds.push((t.id, why, fresh)),
                // Agents stopped before, and nothing holds them (a restart
                // in between, the setting turned on): they may go again.
                None if !ai.stopped_agents.is_empty() && ai.resumes_agents() => waiting.push(t.id),
                None => {}
            }
        }
        let mut stopped = false;
        for (tab, why, fresh) in &holds {
            let mut agents = Vec::new();
            if let Some(rt) = st.ai.get_mut(tab)
                && let Some(a) = stop_for_limit(rt, why, *fresh)
            {
                stopped = true;
                agents.extend(a);
            }
            for rt in st.ai_away.get_mut(tab).into_iter().flatten() {
                if let Some(a) = stop_for_limit(rt, why, *fresh) {
                    stopped = true;
                    agents.extend(a);
                }
            }
            if !agents.is_empty()
                && let Some(TabKind::Ai(ai)) = st.tree.tab_mut(*tab).map(|t| &mut t.kind)
            {
                for a in agents {
                    if !ai.stopped_agents.iter().any(|x| x.task == a.task) {
                        ai.stopped_agents.push(a);
                    }
                }
                tree_changed = true;
                self.save_soon.notify_one();
            }
        }
        if tree_changed {
            st.broadcast_tree();
        }
        // Back under: what waited goes, as at the end of a turn.
        for tab in freed.into_iter().chain(waiting) {
            let idle = match st.ai.get_mut(&tab) {
                Some(rt) => {
                    rt.allow_over = false;
                    rt.transcript.status.state == AiState::Idle
                }
                None => true,
            };
            if idle {
                self.send_next_waiting(st, tab);
            }
        }
        if stopped || tree_changed {
            self.ai_dirty.notify_one();
        }
    }

    /// What became of the agents a tab's conversations asked to stop
    /// (`settle_agent_stops`): those that finished by themselves or would
    /// not stop are not to start again. Once all are known, what waited for
    /// that goes (when nothing holds and Claude is free).
    fn ai_settle_stops(self: &Arc<Self>, st: &mut State, tab: TabId) {
        let now = unix_now();
        let mut known = Vec::new();
        if let Some(rt) = st.ai.get_mut(&tab) {
            known.extend(settle_agent_stops(rt, tab, now));
        }
        for rt in st.ai_away.get_mut(&tab).into_iter().flatten() {
            known.extend(settle_agent_stops(rt, tab, now));
        }
        if known.is_empty() {
            return;
        }
        let gone: Vec<&String> = known.iter().filter(|(_, o)| matches!(o, AgentOutcome::Finished | AgentOutcome::Failed(_))).map(|(t, _)| t).collect();
        if !gone.is_empty()
            && let Some(TabKind::Ai(ai)) = st.tree.tab_mut(tab).map(|t| &mut t.kind)
        {
            ai.stopped_agents.retain(|a| !gone.contains(&&a.task));
            st.broadcast_tree();
            self.save_soon.notify_one();
        }
        self.ai_dirty.notify_one();
        let free = ai_tab(st, tab).is_some_and(|a| a.held.is_none()) && st.ai.get(&tab).is_none_or(|rt| rt.transcript.status.state == AiState::Idle);
        if free && !stops_pending(st, tab) {
            self.send_next_waiting(st, tab);
        }
    }

    /// What waits for Claude to be free goes, first things first: the
    /// message about the agents the spending stop stopped (when they start
    /// again by themselves, or the user asked; once it is known which
    /// stopped), else the next queued message.
    fn send_next_waiting(self: &Arc<Self>, st: &mut State, tab: TabId) {
        let Some(ai) = ai_tab(st, tab) else { return };
        let asked = st.ai.get(&tab).is_some_and(|rt| rt.resume_asked);
        if !ai.stopped_agents.is_empty() && (ai.resumes_agents() || asked) {
            if !stops_pending(st, tab) {
                self.send_resume(st, tab);
            }
            return;
        }
        self.send_next_queued(st, tab);
    }

    /// Tells Claude which background agents the spending stop stopped, to
    /// start again those still needed (a message of Shed's, in its tag),
    /// and forgets them.
    fn send_resume(self: &Arc<Self>, st: &mut State, tab: TabId) {
        let Some(TabKind::Ai(ai)) = st.tree.tab_mut(tab).map(|t| &mut t.kind) else { return };
        if ai.stopped_agents.is_empty() {
            return;
        }
        let text = shed_ai::resume::message(&ai.stopped_agents, ai.session.as_deref());
        info!(%tab, agents = ai.stopped_agents.len(), "telling Claude to start again the agents the spending stop stopped");
        ai.stopped_agents.clear();
        st.broadcast_tree();
        self.save_soon.notify_one();
        if let Some(rt) = st.ai.get_mut(&tab) {
            rt.resume_asked = false;
        }
        self.ai_send_as(st, u64::MAX, tab, text, Vec::new(), true);
        self.ai_dirty.notify_one();
    }

    /// The agents the spending stop stopped: started again now (Resume
    /// Agents; once Claude is free if it is busy), or forgotten.
    pub(super) fn ai_resume_agents(self: &Arc<Self>, client: ClientId, tab: TabId, send: bool) {
        let mut st = self.lock();
        let Some(ai) = ai_tab(&st, tab) else { return };
        if ai.stopped_agents.is_empty() {
            return;
        }
        if !send {
            if let Some(TabKind::Ai(ai)) = st.tree.tab_mut(tab).map(|t| &mut t.kind) {
                ai.stopped_agents.clear();
            }
            st.broadcast_tree();
            self.save_soon.notify_one();
            return;
        }
        if held(&st, tab) {
            return st.send(client, KeeperMsg::Error("Over your spending limit: the agents can start again once it lets go".into()));
        }
        let Some(rt) = self.ai_rt(&mut st, tab) else { return };
        rt.resume_asked = true;
        if rt.transcript.status.state == AiState::Idle {
            self.send_next_waiting(&mut st, tab);
        }
    }

    /// Checks the spending stops now and then (`ai_check_spend`): a window
    /// resets, a pace catches up, shed.toml changes, between Claude Code's
    /// reports. And agents asked to stop that take too long.
    pub(crate) async fn spend_loop(self: Arc<Self>) {
        let mut tick = tokio::time::interval(Duration::from_secs(5));
        let mut n = 0u32;
        loop {
            tick.tick().await;
            let mut st = self.lock();
            let stopping: Vec<TabId> = st.ai.iter().chain(st.ai_away.iter().flat_map(|(t, rts)| rts.iter().map(move |rt| (t, rt)))).filter(|(_, rt)| !rt.agent_stops.is_empty()).map(|(t, _)| *t).collect();
            for tab in stopping {
                self.ai_settle_stops(&mut st, tab);
            }
            if n.is_multiple_of(4) {
                self.ai_check_spend(&mut st);
            } else if fence_defaults(&mut st) {
                // (A tab opened or loaded since shows its fence soon.)
                st.broadcast_tree();
            }
            n = n.wrapping_add(1);
        }
    }

    fn ai_exited(&self, tab: TabId, generation: u64, status: Option<std::process::ExitStatus>) {
        let mut st = self.lock();
        let Some((rt, shown)) = st.ai_of_process(tab, generation) else { return };
        if !shown {
            // Gone in the background: its session file has what it did.
            warn!(?tab, session = ?rt.transcript.status.session, "Claude Code stopped in the background");
            if let Some(away) = st.ai_away.get_mut(&tab) {
                away.retain(|rt| rt.generation != generation);
            }
            drop(st);
            return self.ai_dirty.notify_one();
        }
        let busy = rt.transcript.status.state != AiState::Idle;
        rt.input = None;
        rt._kill = None;
        rt.pending.clear();
        rt.transcript.stopped();
        if status.is_some_and(|s| !s.success()) || busy {
            let tail = rt.stderr.lock().unwrap().trim().to_string();
            let last = tail.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("").to_string();
            let why = if last.is_empty() { "Claude Code stopped".to_string() } else { format!("Claude Code stopped: {last}") };
            warn!(?tab, "{why}");
            rt.transcript.notice(why, true);
        }
        drop(st);
        self.ai_dirty.notify_one();
    }

    pub(super) fn ai_stop(&self, tab: TabId) {
        let mut st = self.lock();
        if let Some(rt) = st.ai.get_mut(&tab) {
            rt.control(json!({"subtype": "interrupt"}));
        }
    }

    pub(super) fn ai_answer(&self, tab: TabId, request: String, allow: bool, always: bool) {
        // `*` answers every request waiting (for testing without a window).
        if request == "*" {
            let pending: Vec<String> = self.lock().ai.get(&tab).map(|rt| rt.pending.keys().cloned().collect()).unwrap_or_default();
            for r in pending {
                self.ai_answer(tab, r, allow, always);
            }
            return;
        }
        let mut st = self.lock();
        let Some(rt) = st.ai.get_mut(&tab) else { return };
        let Some(req) = rt.pending.remove(&request) else { return };
        let response = if allow {
            let mut r = json!({"behavior": "allow", "updatedInput": req.get("input").cloned().unwrap_or(json!({}))});
            if always && let Some(s) = req.get("permission_suggestions") {
                r["updatedPermissions"] = s.clone();
            }
            r
        } else {
            json!({"behavior": "deny", "message": "The user said no."})
        };
        rt.write(json!({"type": "control_response", "response": {"subtype": "success", "request_id": request, "response": response}}));
        rt.transcript.answer(&request, allow);
        drop(st);
        self.ai_dirty.notify_one();
    }

    /// Answers Claude's questions: the tool goes ahead with the answers in
    /// its input, where Claude Code reads them.
    pub(super) fn ai_answer_questions(&self, tab: TabId, request: String, answers: Vec<String>) {
        let mut st = self.lock();
        let Some(rt) = st.ai.get_mut(&tab) else { return };
        let Some(req) = rt.pending.remove(&request) else { return };
        let input = req.get("input").cloned().unwrap_or(json!({}));
        let questions = shed_ai::parse_questions(&input);
        let updated = shed_ai::answered_input(&input, &questions, &answers);
        let response = json!({"behavior": "allow", "updatedInput": updated});
        rt.write(json!({"type": "control_response", "response": {"subtype": "success", "request_id": request, "response": response}}));
        rt.transcript.answer_questions(&request, answers);
        drop(st);
        self.ai_dirty.notify_one();
    }

    /// Shows another session (or a new one) in the tab. The one shown
    /// before goes on in the background while Claude is at it (its process
    /// kept, shown again when it is opened again); otherwise its process
    /// stops, and one starts for the new session with the next prompt.
    /// With `fork`, a fork of `session` is shown instead (`AiTab::fork_of`).
    pub(super) fn ai_open_session(self: &Arc<Self>, tab: TabId, session: Option<String>, fork: bool) {
        let mut st = self.lock();
        let Some(TabKind::Ai(ai)) = st.tree.tab(tab).map(|t| &t.kind) else { return };
        // The same session again, Claude at it: it stays as it is (else it
        // is read again, as the files have it now).
        if !fork && session.is_some() && session == ai.session && st.ai.get(&tab).is_some_and(AiRt::has_work) {
            return;
        }
        let Some(t) = st.tree.tab_mut(tab) else { return };
        let TabKind::Ai(ai) = &mut t.kind else { return };
        // A draft session has no Claude Code session yet: a new one starts
        // with its first message. So does a fork, from a copy of its session.
        (ai.session, ai.draft_session, ai.fork_of) = match session {
            Some(key) if fork && !AiTab::is_draft_key(&key) => (None, None, Some(key)),
            Some(key) if AiTab::is_draft_key(&key) => (None, Some(key), None),
            other => (other, None, None),
        };
        ai.activity = AiActivity::Idle;
        // Access given for the conversation shown goes with it.
        let session_grants = ai.grants.iter().any(|g| g.this_session);
        ai.grants.retain(|g| !g.this_session);
        let ai = ai.clone();
        if session_grants {
            info!(?tab, "access given for the conversation taken back: another one is shown");
            if let Some(f) = self.fence_start(&st, tab, &ai, unix_now())
                && let Err(e) = self.write_fence(tab, &f.fence, None)
            {
                warn!(%tab, "cannot write the fence for the hook: {e}");
            }
        }
        if let Some(mut rt) = st.ai.remove(&tab) {
            if rt.has_work() {
                info!(?tab, session = ?rt.transcript.status.session, "Claude Code goes on in the background");
                st.ai_away.entry(tab).or_default().push(rt);
            } else {
                rt.stop();
            }
        }
        // Going on in the background: shown again as it is, process and all.
        let back = ai.session.as_ref().and_then(|id| {
            let away = st.ai_away.get_mut(&tab)?;
            let i = away.iter().position(|rt| rt.transcript.status.session.as_ref() == Some(id))?;
            Some(away.remove(i))
        });
        if let Some(mut rt) = back {
            rt.transcript.touch_all();
            let info = (!rt.commands.is_empty()).then(|| KeeperMsg::AiInfo { tab, commands: rt.commands.clone(), models: rt.models.clone() });
            let activity = activity_of(&rt);
            st.ai.insert(tab, rt);
            if let Some(TabKind::Ai(ai)) = st.tree.tab_mut(tab).map(|t| &mut t.kind) {
                ai.activity = activity;
            }
            if let Some(info) = info {
                st.send_windows(info);
            }
            ai_away_to_tree(&mut st, tab);
            st.broadcast_tree();
            drop(st);
            self.save_soon.notify_one();
            self.ai_dirty.notify_one();
            return;
        }
        ai_away_to_tree(&mut st, tab);
        st.broadcast_tree();
        drop(st);
        self.save_soon.notify_one();
        // Read off the lock; windows get it whole once it is.
        self.ai_load(tab, *ai, move |keeper, st, transcript| {
            let Some(transcript) = transcript else { return };
            let mut rt = AiRt::new(transcript);
            rt.transcript.touch_all();
            st.ai.insert(tab, rt);
            keeper.ai_dirty.notify_one();
        });
    }

    /// Deletes a session of the tab's folder and those going on from it
    /// (they read their beginning from its file): their files move to the
    /// trash (`ai-trash`, pruned after a while), their drafts go. Refused
    /// while another AI tab shows one of them; this tab, showing one, goes
    /// to a new session first, its Claude Code stopped.
    pub(super) fn ai_delete_session(self: &Arc<Self>, client: ClientId, tab: TabId, session: String) {
        let ai = {
            let st = self.lock();
            match ai_tab(&st, tab) {
                Some(ai) if shed_ai::sessions::is_session_id(&session) && !AiTab::is_draft_key(&session) => ai,
                Some(_) => return st.send(client, KeeperMsg::Error(format!("not a Claude Code session: {session:?}"))),
                None => return st.send(client, KeeperMsg::Error("no such AI tab".into())),
            }
        };
        let keeper = self.clone();
        let trash = self.cfg.state_dir.join("ai-trash");
        tokio::spawn(async move {
            let (folder, first) = (ai.folder.clone(), session.clone());
            let found = tokio::task::spawn_blocking(move || {
                if !shed_ai::sessions::sessions_dir(&folder).join(format!("{first}.jsonl")).is_file() {
                    return None;
                }
                // Forks made from them are not taken (they hold their beginning).
                let listed = shed_ai::list_sessions(&folder);
                let mut ids = vec![first.clone()];
                ids.extend(shed_ai::going_on_from(&listed, &first));
                Some((ids, listed))
            })
            .await
            .ok()
            .flatten();
            let Some((ids, listed)) = found else {
                return keeper.lock().send(client, KeeperMsg::Error(format!("no session {session:?} in {}", ai.folder.display())));
            };
            let dir = shed_ai::sessions::sessions_dir(&ai.folder);
            let (shown_here, stopped_away) = {
                let mut st = keeper.lock();
                let shows = |a: &AiTab| {
                    (a.session.as_ref().or(a.fork_of.as_ref()).is_some_and(|s| ids.contains(s)) || a.away.iter().any(|w| ids.contains(&w.session)))
                        && shed_ai::sessions::sessions_dir(&a.folder) == dir
                };
                let elsewhere = st.tree.benches.iter().flat_map(|b| &b.tabs).filter(|t| t.id != tab).filter_map(|t| t.ai_info()).any(shows);
                if elsewhere {
                    return st.send(client, KeeperMsg::Error("That session is open in another tab; close it there first.".into()));
                }
                let Some(TabKind::Ai(here)) = st.tree.tab_mut(tab).map(|t| &mut t.kind) else {
                    return st.send(client, KeeperMsg::Error("no such AI tab".into()));
                };
                let shown = here.session.as_ref().or(here.fork_of.as_ref()).is_some_and(|s| ids.contains(s));
                // Their drafts have nothing to go with any more.
                here.drafts.retain(|d| !ids.contains(&d.session));
                // Going on in the background: they stop.
                let mut stopped = false;
                if let Some(away) = st.ai_away.get_mut(&tab) {
                    let before = away.len();
                    away.retain(|rt| rt.transcript.status.session.as_ref().is_none_or(|s| !ids.contains(s)));
                    stopped = away.len() != before;
                }
                ai_away_to_tree(&mut st, tab);
                if !shown {
                    st.broadcast_tree();
                }
                (shown, stopped)
            };
            if shown_here {
                keeper.ai_open_session(tab, None, false);
            }
            if shown_here || stopped_away {
                // Its Claude Code, stopped, writes no more to the files.
                tokio::time::sleep(Duration::from_millis(300)).await;
            }
            keeper.save_soon.notify_one();
            let (folder, gone) = (ai.folder.clone(), ids.clone());
            let moved = tokio::task::spawn_blocking(move || {
                // The forks that stay still name what they were forked from.
                if let Err(e) = shed_ai::sessions::keep_fork_marks(&folder, &listed, &gone) {
                    warn!("cannot keep the forks' marks: {e}");
                }
                shed_ai::trash_sessions(&folder, &gone, &trash)
            })
            .await;
            let st = keeper.lock();
            match moved {
                Ok(Ok(to)) => {
                    info!(?tab, session, more = ids.len() - 1, to = %to.display(), "Claude Code session moved to the trash");
                    let more = match ids.len() - 1 {
                        0 => String::new(),
                        1 => " and 1 later session".into(),
                        n => format!(" and {n} later sessions"),
                    };
                    st.send(client, KeeperMsg::Done(format!("deleted the session{more}")));
                }
                Ok(Err(e)) => st.send(client, KeeperMsg::Error(format!("cannot delete the session: {e}"))),
                Err(e) => st.send(client, KeeperMsg::Error(format!("cannot delete the session: {e}"))),
            }
        });
    }

    /// Lets go of the browser for AI tabs connected longer than `[ai]
    /// browser_minutes`, and takes back grants beyond the fence whose time
    /// is up (checked every few seconds; the hook holds a grant's end to
    /// the second by itself).
    pub(crate) async fn browser_loop(self: Arc<Self>) {
        let mut tick = tokio::time::interval(Duration::from_secs(5));
        loop {
            tick.tick().await;
            let now = unix_now();
            let over: Vec<TabId> = {
                let st = self.lock();
                st.tree.benches.iter().flat_map(|b| &b.tabs).filter(|t| t.ai_info().is_some_and(|a| a.grants.iter().any(|g| !g.active(now)))).map(|t| t.id).collect()
            };
            for tab in over {
                info!(%tab, "access beyond the fence is over");
                self.ai_edit_tab(tab, |ai| ai.grants.retain(|g| g.active(now)));
            }
            let expired: Vec<TabId> = {
                let st = self.lock();
                st.tree
                    .benches
                    .iter()
                    .flat_map(|b| &b.tabs)
                    .filter(|t| t.ai_info().is_some_and(|a| a.browser && a.browser_until.is_some_and(|u| u <= now)))
                    .map(|t| t.id)
                    .collect()
            };
            for tab in expired {
                info!(%tab, "the browser's time is up: disconnecting the AI tab");
                self.ai_edit_tab(tab, |ai| ai.browser = false);
            }
        }
    }

    pub(super) fn ai_settings(&self, tab: TabId, new: AiTab) {
        self.ai_edit_tab(tab, |ai| {
            ai.add_dirs = new.add_dirs;
            ai.model = new.model;
            ai.mode = new.mode;
            ai.effort = new.effort;
            ai.follow = new.follow;
            ai.drafts = new.drafts;
            // (A draft session only while no Claude Code session is shown.)
            if ai.session.is_none() {
                ai.draft_session = new.draft_session;
            }
            ai.unsent = new.unsent;
            ai.viewed = new.viewed;
            ai.explained = new.explained;
            ai.asked = new.asked;
            ai.review_closed = new.review_closed;
            ai.browser = new.browser;
            ai.fence = new.fence;
        });
    }

    /// Changes one thing of an AI tab's (`AiChange`), leaving the rest.
    pub(super) fn ai_change(&self, tab: TabId, change: AiChange) {
        self.ai_edit_tab(tab, |ai| match change {
            AiChange::Settings { model, mode, effort, follow, browser, add_dirs } => {
                if let Some(model) = model {
                    ai.model = model;
                }
                if let Some(mode) = mode {
                    ai.mode = mode;
                }
                if let Some(effort) = effort {
                    ai.effort = effort;
                }
                if let Some(follow) = follow {
                    ai.follow = follow;
                }
                if let Some(browser) = browser {
                    ai.browser = browser;
                }
                if let Some(dirs) = add_dirs {
                    ai.add_dirs = dirs;
                }
            }
            AiChange::Unsent(text) => ai.unsent = text,
            AiChange::AddDraft { session, text } => {
                let session = match session.or_else(|| ai.session_key().map(str::to_string)) {
                    // A new session's first draft, under a key chosen by the client.
                    Some(s) if AiTab::is_draft_key(&s) && ai.session.is_none() && ai.draft_session.is_none() => {
                        ai.draft_session = Some(s.clone());
                        s
                    }
                    Some(s) => s,
                    None => {
                        // The first draft of a new session makes it a draft session.
                        let key = AiTab::new_draft_key();
                        ai.draft_session = Some(key.clone());
                        key
                    }
                };
                ai.drafts.push(shed_model::Draft { session, text });
            }
            AiChange::EditDraft { index, session, old, text } => {
                if let Some(d) = ai.drafts.get_mut(index as usize).filter(|d| d.session == session && d.text == old) {
                    d.text = text;
                }
            }
            AiChange::RemoveDraft { index, session, text } => {
                let i = index as usize;
                if ai.drafts.get(i).is_some_and(|d| d.session == session && d.text == text) {
                    ai.drafts.remove(i);
                }
            }
            AiChange::Viewed { key, hash, viewed } => {
                ai.viewed.retain(|(k, _)| *k != key);
                if viewed {
                    ai.viewed.push((key, hash));
                }
                // Old marks of changes long gone do not pile up.
                if ai.viewed.len() > VIEWED_KEPT {
                    let n = ai.viewed.len() - VIEWED_KEPT;
                    ai.viewed.drain(..n);
                }
            }
            AiChange::Explained(found) => {
                for (key, hash, text) in found {
                    ai.explained.retain(|(k, _, _)| *k != key);
                    ai.explained.push((key, hash, text));
                }
                if ai.explained.len() > EXPLAINED_KEPT {
                    let n = ai.explained.len() - EXPLAINED_KEPT;
                    ai.explained.drain(..n);
                }
            }
            AiChange::Asked { about, question, answer } => {
                ai.asked.push((about, question, answer));
                // The oldest go first.
                if ai.asked.len() > ASKED_KEPT {
                    let n = ai.asked.len() - ASKED_KEPT;
                    ai.asked.drain(..n);
                }
            }
            AiChange::ForgetAsked { about } => ai.asked.retain(|(a, _, _)| *a != about),
            AiChange::Spend(spend) => ai.spend = spend,
            AiChange::ResumeAgents(on) => ai.resume_agents = on,
            AiChange::ReviewClosed(mut keys) => {
                // Repositories and folders long gone do not pile up.
                if keys.len() > AiTab::REVIEW_CLOSED_KEPT {
                    keys.drain(..keys.len() - AiTab::REVIEW_CLOSED_KEPT);
                }
                ai.review_closed = keys;
            }
            AiChange::Fence(on) => ai.fence = on,
            // (Given through `ai_grant`, which checks the path first.)
            AiChange::Grant { .. } => {}
            AiChange::Revoke { path } => ai.grants.retain(|g| g.path != path),
        });
    }

    /// Applies `edit` to an AI tab, then does what the change asks of its
    /// Claude Code (model, mode, browser, a restart for folders or effort),
    /// tells the windows and saves soon.
    fn ai_edit_tab(&self, tab: TabId, edit: impl FnOnce(&mut AiTab)) {
        let mut st = self.lock();
        let minutes = st.config.ai.browser_minutes;
        let Some(t) = st.tree.tab_mut(tab) else { return };
        let TabKind::Ai(ai) = &mut t.kind else { return };
        let old = ai.clone();
        edit(ai);
        if ai.mode.is_empty() {
            ai.mode = "default".into();
        }
        // Connected by hand just now: for `[ai] browser_minutes` at most.
        if !ai.browser {
            ai.browser_until = None;
        } else if !old.browser {
            ai.browser_until = (minutes > 0).then(|| unix_now() + minutes * 60);
            info!(%tab, ?ai.browser_until, "an AI tab connected to the browser");
        } else {
            ai.browser_until = old.browser_until;
        }
        let ai = ai.clone();
        // One AI tab at a time uses the browser: connecting this one lets go
        // of any other, in any bench.
        let mut let_go = Vec::new();
        if ai.browser && !old.browser {
            for other in st.tree.benches.iter_mut().flat_map(|b| &mut b.tabs).filter(|t| t.id != tab) {
                if let TabKind::Ai(o) = &mut other.kind
                    && o.browser
                {
                    o.browser = false;
                    o.browser_until = None;
                    let_go.push(other.id);
                }
            }
        }
        for other in let_go {
            if let Some(rt) = st.ai.get_mut(&other)
                && rt.input.is_some()
            {
                rt.control(browser_servers(false));
            }
        }
        st.broadcast_tree();
        if let Some(rt) = st.ai.get_mut(&tab)
            && rt.input.is_some()
        {
            if ai.model != old.model {
                rt.control(json!({"subtype": "set_model", "model": ai.model.clone().unwrap_or_else(|| "default".into())}));
            }
            if ai.mode != old.mode {
                rt.control(json!({"subtype": "set_permission_mode", "mode": ai.mode}));
            }
            // Mid-turn too: Claude Code takes the browser's tools on or off.
            if ai.browser != old.browser {
                rt.control(browser_servers(ai.browser));
            }
        }
        // The fence: its file for the hook at once (file tools follow it
        // from now on), notices in the conversation, and Claude Code started
        // again for the rest (its sandbox, what Claude is told).
        let now = unix_now();
        let default = st.config.ai.fence;
        let (notices, narrowed, write_gone) = fence_changes(&old, &ai, default, now);
        if (old.grants != ai.grants || old.fence != ai.fence)
            && let Some(f) = self.fence_start(&st, tab, &ai, now)
            && let Err(e) = self.write_fence(tab, &f.fence, None)
        {
            warn!(%tab, "cannot write the fence for the hook: {e}");
        }
        if let Some(rt) = st.ai.get_mut(&tab) {
            rt.narrowed |= narrowed;
            let busy = rt.input.is_some() && rt.transcript.status.state != AiState::Idle;
            for n in &notices {
                rt.transcript.notice(n.clone(), false);
            }
            // Write access taken back mid-turn: commands could still change
            // files there until Claude Code starts again, so the turn stops
            // (as Stop does); read access waits for the turn's end.
            if write_gone && busy && ai.fence.unwrap_or(default) {
                rt.control(json!({"subtype": "interrupt"}));
                rt.transcript.notice("Stopped: write access was taken back while Claude worked; send a message to go on", false);
            }
        }
        // Folders, effort and the fence are fixed when it starts: it starts
        // again with the next prompt.
        let force = rt_folders_changed(&old, &ai);
        self.ai_restart_if_due(&mut st, tab, force);
        drop(st);
        if !notices.is_empty() {
            self.ai_dirty.notify_one();
        }
        self.save_soon.notify_one();
    }

    /// Sends what changed in conversations, a few times a second at most,
    /// and keeps each AI tab's activity and session in the tree.
    pub(super) async fn ai_flush_loop(self: Arc<Self>) {
        loop {
            self.ai_dirty.notified().await;
            tokio::time::sleep(FLUSH_EVERY).await;
            let mut st = self.lock();
            let mut updates = Vec::new();
            let mut notes: Vec<(TabId, PathBuf, String, CopyOf)> = Vec::new();
            let mut tree_changed = false;
            // Those going on in the background that are done stop (their
            // session files have it all; opening one again reads it).
            let away_tabs: Vec<TabId> = st.ai_away.keys().copied().collect();
            for tab in away_tabs {
                let away = st.ai_away.get_mut(&tab).unwrap();
                away.retain_mut(|rt| {
                    // (Nobody sees its changes until it is shown again, whole.)
                    rt.transcript.take_update();
                    let keep = rt.has_work();
                    if !keep {
                        info!(?tab, session = ?rt.transcript.status.session, "Claude Code done in the background");
                        rt.stop();
                    }
                    keep
                });
                if away.is_empty() {
                    st.ai_away.remove(&tab);
                }
                tree_changed |= ai_away_to_tree(&mut st, tab);
            }
            let tabs: Vec<TabId> = st.ai.keys().copied().collect();
            for tab in tabs {
                let rt = st.ai.get_mut(&tab).unwrap();
                let (one, from) = rt.transcript.take_update();
                // Entries changed in place (a background agent's progress) go
                // alone, not with everything after them.
                if !one.is_empty() {
                    let entries = one.iter().map(|&i| (i as u32, glimpse(&mut rt.transcript.entries[i]))).collect();
                    updates.push(KeeperMsg::AiEntries { tab, entries, status: rt.transcript.status.clone() });
                }
                if let Some(from) = from {
                    let entries = rt.transcript.entries[from.min(rt.transcript.entries.len())..].to_vec();
                    updates.push(KeeperMsg::AiUpdate { tab, from: from as u32, entries, status: rt.transcript.status.clone() });
                }
                let activity = activity_of(rt);
                let session = rt.transcript.status.session.clone();
                let copy_of = rt.copy_of.clone();
                if let Some(t) = st.tree.tab_mut(tab)
                    && let TabKind::Ai(ai) = &mut t.kind
                {
                    if ai.activity != activity {
                        ai.activity = activity;
                        tree_changed = true;
                    }
                    if let Some(new) = session.as_ref().filter(|s| ai.session.as_ref() != Some(*s)) {
                        // The drafts go with the conversation: from the draft
                        // session it started from, or to the copy an edit makes.
                        if let Some(old) = ai.session.clone().or(ai.draft_session.take()) {
                            ai.move_drafts(&old, new);
                        }
                        ai.draft_session = None;
                        ai.fork_of = None;
                        // A copy Claude Code made: Shed notes where it came
                        // from (its files do not say which copies are forks).
                        if let Some(c) = copy_of {
                            notes.push((tab, ai.folder.clone(), new.clone(), c));
                        }
                        ai.session = session;
                        tree_changed = true;
                        self.save_soon.notify_one();
                    }
                }
            }
            for msg in updates {
                st.send_windows(msg);
            }
            if tree_changed {
                st.broadcast_tree();
            }
            // Noted off the lock (a fork's note reads its original's title).
            for (tab, folder, new, copy) in notes {
                if let Some(rt) = st.ai.get_mut(&tab) {
                    rt.copy_of = None;
                }
                tokio::task::spawn_blocking(move || {
                    let (of, fork) = match &copy.fork {
                        Some(original) => (original.as_str(), true),
                        None => (copy.from.as_str(), false),
                    };
                    match shed_ai::sessions::note_origin(&folder, &new, of, fork) {
                        Ok(()) => info!(session = new, of, fork, "noted where a session came from"),
                        Err(e) => warn!(session = new, of, "cannot note where a session came from: {e}"),
                    }
                });
            }
            // Commands in the background: their last line of output, now and then.
            if !st.ai_tailing && st.ai.values().any(|rt| !rt.transcript.output_files().is_empty()) {
                st.ai_tailing = true;
                tokio::spawn(self.clone().ai_tail_loop());
            }
        }
    }

    /// Reads the last line each command going on in the background wrote
    /// (Claude Code writes their output to files), every few seconds while
    /// any runs in a tab's shown conversation; it shows as what the command
    /// does now.
    async fn ai_tail_loop(self: Arc<Self>) {
        loop {
            tokio::time::sleep(OUTPUT_EVERY).await;
            let files: Vec<(TabId, usize, String)> = {
                let mut st = self.lock();
                let files: Vec<_> = st.ai.iter().flat_map(|(tab, rt)| rt.transcript.output_files().into_iter().map(|(i, f)| (*tab, i, f))).collect();
                if files.is_empty() {
                    st.ai_tailing = false;
                    return;
                }
                files
            };
            let lines = tokio::task::spawn_blocking(move || {
                files.into_iter().filter_map(|(tab, i, f)| Some((tab, i, shed_ai::background::last_output_line(std::path::Path::new(&f), 160)?))).collect::<Vec<_>>()
            })
            .await
            .unwrap_or_default();
            let mut st = self.lock();
            let mut changed = false;
            for (tab, i, line) in lines {
                if let Some(rt) = st.ai.get_mut(&tab) {
                    changed |= rt.transcript.set_output_line(i, line);
                }
            }
            drop(st);
            if changed {
                self.ai_dirty.notify_one();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the conversation is told as the fence changes, and what the
    /// keeper does about it.
    #[test]
    fn fence_changes_are_noticed() {
        let grant = |path: &str, write: bool, until: Option<u64>| shed_model::AccessGrant { path: path.into(), write, until, this_session: false, at: 1 };
        let tab = |grants: Vec<shed_model::AccessGrant>, fence: Option<bool>| AiTab { grants, fence, ..Default::default() };
        // Given for reading until a time.
        let (n, narrowed, write_gone) = fence_changes(&tab(vec![], None), &tab(vec![grant("/w/other", false, Some(100))], None), true, 50);
        assert_eq!(n.len(), 1);
        assert!(n[0].starts_with("Access granted: Claude may read /w/other until "), "{n:?}");
        assert!(!narrowed && !write_gone);
        // Its time up: over; taken back before: taken back. Write access gone stops a turn.
        let (n, narrowed, write_gone) = fence_changes(&tab(vec![grant("/w/other", true, Some(100))], None), &tab(vec![], None), true, 100);
        assert!(n[0].starts_with("Access over: /w/other (it was until "), "{n:?}");
        assert!(narrowed && write_gone);
        let (n, _, write_gone) = fence_changes(&tab(vec![grant("/w/other", false, None)], None), &tab(vec![], None), true, 100);
        assert_eq!(n, ["Access taken back: /w/other"]);
        assert!(!write_gone, "read access waits for the turn's end");
        // The fence turned on narrows; off does not.
        let (n, narrowed, _) = fence_changes(&tab(vec![], Some(false)), &tab(vec![], None), true, 0);
        assert!(n[0].starts_with("Fence on") && narrowed);
        let (n, narrowed, _) = fence_changes(&tab(vec![], None), &tab(vec![], Some(false)), true, 0);
        assert!(n[0].starts_with("Fence off") && !narrowed);
        assert!(fence_changes(&tab(vec![], None), &tab(vec![], Some(true)), true, 0).0.is_empty(), "the same as shed.toml's: nothing changes");
    }

    /// A running agent goes out with its latest steps; the keeper keeps all.
    #[test]
    fn a_running_agent_goes_out_light() {
        let step = |n: usize| shed_ai::Entry::Assistant { text: format!("step {n}"), at: 0, uuid: String::new() };
        let run = shed_ai::Run { steps: (0..30).map(step).collect(), skipped: 2, ..Default::default() };
        let mut entry = shed_ai::Entry::Tool(shed_ai::Tool { name: "Agent".into(), run: Some(Box::new(run)), ..Default::default() });
        let shed_ai::Entry::Tool(sent) = glimpse(&mut entry) else { panic!() };
        let sent = sent.run.unwrap();
        assert_eq!((sent.steps.len(), sent.skipped), (LIVE_STEPS, 2 + 30 - LIVE_STEPS as u32));
        assert_eq!(sent.steps.last(), Some(&step(29)));
        let shed_ai::Entry::Tool(kept) = &mut entry else { panic!() };
        assert_eq!(kept.run.as_ref().unwrap().steps.len(), 30);
        // Ended: all of it.
        kept.run.as_mut().unwrap().state = shed_ai::RunState::Done;
        let shed_ai::Entry::Tool(sent) = glimpse(&mut entry) else { panic!() };
        assert_eq!(sent.run.unwrap().steps.len(), 30);
    }
}

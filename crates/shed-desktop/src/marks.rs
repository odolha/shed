//! Small marks on a bench's icon: it is at work, or it is parked.
//!
//! [`MarkTracker`] follows the tree the window process already has and says
//! which benches' marks changed. A bench is at work while Claude is (a turn,
//! or work it started in the background: agents, background commands,
//! watches), while a pane's AI prompt asks, or while a pane runs a command
//! that is not an interactive program (an editor, a pager, a shell, ssh,
//! tmux, top, …) for longer than [`COMMAND_AFTER`], so short commands do not
//! flicker the icon. Going back to idle waits [`IDLE_AFTER`], so brief gaps
//! between turns or commands do not either.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use shed_model::{AiActivity, BenchId, PaneId, Shed, Tool};

/// What a bench's icon is marked with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Marks {
    /// Something in the bench is at work: a dot in the top right corner.
    pub working: bool,
    /// The bench is parked: a dim pause mark in the bottom left corner,
    /// and its colours muted.
    pub parked: bool,
}

impl Marks {
    pub const NONE: Marks = Marks { working: false, parked: false };

    pub fn is_empty(self) -> bool {
        self == Self::NONE
    }

    /// The marks in words, for file names: `working`, `parked`, `working-parked`.
    pub fn name(self) -> &'static str {
        match (self.working, self.parked) {
            (false, false) => "plain",
            (true, false) => "working",
            (false, true) => "parked",
            (true, true) => "working-parked",
        }
    }
}

/// How long a command runs before it counts as work.
pub const COMMAND_AFTER: Duration = Duration::from_secs(3);
/// How long a bench stays marked at work after the work stops.
pub const IDLE_AFTER: Duration = Duration::from_millis(1500);

/// Programs that wait on the user rather than work: running one is not work.
const INTERACTIVE: &[&str] = &[
    // Shells and multiplexers.
    "bash", "zsh", "fish", "sh", "dash", "nu", "tmux", "screen", "zellij", "byobu",
    // Editors, pagers, file managers, Git and other TUIs.
    "vi", "vim", "nvim", "view", "vimdiff", "nano", "emacs", "micro", "hx", "helix", "kak", "joe", "ne", "mcedit",
    "less", "more", "most", "man", "info", "mc", "ranger", "lf", "nnn", "yazi", "lazygit", "tig", "gitui", "fzf",
    // Monitors.
    "top", "htop", "btop", "atop", "glances", "nvtop", "iotop", "watch",
    // Other machines and databases.
    "ssh", "mosh", "telnet", "et", "psql", "mysql", "mariadb", "sqlite3", "redis-cli", "mongosh",
    // Assistants in a terminal, which wait on you as much as they work.
    "claude", "codex", "aider", "gemini",
];

/// Interpreters that are interactive only without a script.
const REPLS: &[&str] = &["python", "python3", "ipython", "node", "irb", "ghci", "lua", "R", "julia", "deno", "bun"];

/// Whether a pane's foreground program counts as work.
pub fn counts_as_work(tool: &Tool) -> bool {
    let Some(first) = tool.argv.first() else { return false };
    let name = first.rsplit('/').next().unwrap_or(first);
    let name = name.strip_prefix('-').unwrap_or(name);
    !(INTERACTIVE.contains(&name) || (REPLS.contains(&name) && tool.argv.len() == 1))
}

/// Whether an AI conversation's activity is work (waiting for the user is not).
fn ai_works(activity: AiActivity) -> bool {
    matches!(activity, AiActivity::Working | AiActivity::Background(_))
}

/// Follows the tree and keeps each running bench's marks, debounced.
#[derive(Default)]
pub struct MarkTracker {
    /// Since when each pane runs commands (one after another counts as
    /// one stretch of work, until the prompt comes back).
    commands: HashMap<PaneId, Instant>,
    /// The marks shown, per bench.
    shown: HashMap<BenchId, Marks>,
    /// Benches shown at work whose work stopped: since when.
    stopped: HashMap<BenchId, Instant>,
}

/// What an [`MarkTracker::update`] found.
#[derive(Debug, Default, PartialEq)]
pub struct MarkUpdate {
    /// Benches whose marks changed.
    pub changed: Vec<BenchId>,
    /// When to look again (a command passing [`COMMAND_AFTER`], a bench's
    /// work having stopped for [`IDLE_AFTER`]), from now.
    pub again_in: Option<Duration>,
}

impl MarkTracker {
    /// A bench's marks as shown (none for a bench not running).
    pub fn marks(&self, bench: BenchId) -> Marks {
        self.shown.get(&bench).copied().unwrap_or_default()
    }

    /// How many things in the bench are at work now (AI tabs, panes), not
    /// debounced: for docks that show a count.
    pub fn busy_count(&self, tree: &Shed, bench: BenchId, now: Instant) -> u32 {
        let Some(b) = tree.bench(bench) else { return 0 };
        b.tabs
            .iter()
            .map(|t| {
                let ai = t.ai_info().is_some_and(|ai| ai_works(ai.activity) || ai.away.iter().any(|a| ai_works(a.activity)));
                let panes = t.panes.iter().filter(|p| self.pane_works(p, now)).count() as u32;
                ai as u32 + panes
            })
            .sum()
    }

    fn pane_works(&self, pane: &shed_model::Pane, now: Instant) -> bool {
        matches!(pane.ai, Some(shed_model::AiState::Asking(_)))
            || self.commands.get(&pane.id).is_some_and(|since| now.duration_since(*since) >= COMMAND_AFTER)
    }

    /// Takes the tree as it is now.
    pub fn update(&mut self, tree: &Shed, now: Instant) -> MarkUpdate {
        let mut again: Option<Duration> = None;
        let mut soon = |d: Duration| again = Some(again.map_or(d, |a| a.min(d)));

        // Commands, by pane: one starting at the prompt starts the wait.
        let mut panes = HashSet::new();
        for pane in tree.benches.iter().flat_map(|b| &b.tabs).flat_map(|t| &t.panes) {
            panes.insert(pane.id);
            match pane.tool.as_ref().filter(|t| counts_as_work(t)) {
                Some(_) => {
                    let ran = now.duration_since(*self.commands.entry(pane.id).or_insert(now));
                    if ran < COMMAND_AFTER {
                        soon(COMMAND_AFTER - ran);
                    }
                }
                None => {
                    self.commands.remove(&pane.id);
                }
            }
        }
        self.commands.retain(|id, _| panes.contains(id));

        let mut changed = Vec::new();
        for bench in &tree.benches {
            let works = bench.tabs.iter().any(|t| {
                t.ai_info().is_some_and(|ai| ai_works(ai.activity) || ai.away.iter().any(|a| ai_works(a.activity)))
                    || t.panes.iter().any(|p| self.pane_works(p, now))
            });
            let was = self.marks(bench.id);
            let working = if works {
                self.stopped.remove(&bench.id);
                true
            } else if was.working {
                let since = *self.stopped.entry(bench.id).or_insert(now);
                let idle = now.duration_since(since);
                if idle >= IDLE_AFTER {
                    self.stopped.remove(&bench.id);
                    false
                } else {
                    soon(IDLE_AFTER - idle);
                    true
                }
            } else {
                false
            };
            let marks = Marks { working, parked: bench.parked };
            if marks != was {
                changed.push(bench.id);
            }
            self.shown.insert(bench.id, marks);
        }
        // Benches no longer running lose their marks.
        let running: HashSet<BenchId> = tree.benches.iter().map(|b| b.id).collect();
        for id in self.shown.keys().filter(|id| !running.contains(id)) {
            if !self.shown[id].is_empty() {
                changed.push(*id);
            }
        }
        self.shown.retain(|id, _| running.contains(id));
        self.stopped.retain(|id, _| running.contains(id));
        MarkUpdate { changed, again_in: again }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shed_model::{AiAway, Bench, BenchColor, Pane, Tab, TabKind};

    fn bench(tabs: Vec<Tab>) -> Bench {
        Bench {
            id: BenchId::new(),
            name: "work".into(),
            color: BenchColor::Blue,
            badge: None,
            cwd: "/".into(),
            active_tab: tabs[0].id,
            tabs,
            aliases: Default::default(),
            closing: false,
            started: false,
            parked: false,
            launcher: "work".into(),
            window: None,
            links: Vec::new(),
            bookmarks: Vec::new(),
        }
    }

    fn ai(tree: &mut Shed) -> &mut shed_model::AiTab {
        match &mut tree.benches[0].tabs[0].kind {
            TabKind::Ai(ai) => ai,
            _ => unreachable!(),
        }
    }

    fn tool(argv: &[&str]) -> Option<Tool> {
        Some(Tool { argv: argv.iter().map(|s| s.to_string()).collect() })
    }

    #[test]
    fn claude_at_work_marks_the_bench_and_idle_waits() {
        let mut tree = Shed { benches: vec![bench(vec![Tab::ai("/tmp".into())])], ..Default::default() };
        let id = tree.benches[0].id;
        let mut marks = MarkTracker::default();
        let t0 = Instant::now();
        assert_eq!(marks.update(&tree, t0), MarkUpdate::default());

        ai(&mut tree).activity = AiActivity::Working;
        assert_eq!(marks.update(&tree, t0).changed, [id], "at once");
        assert!(marks.marks(id).working);
        assert_eq!(marks.update(&tree, t0 + Duration::from_secs(1)), MarkUpdate::default(), "unchanged: nothing to do");

        // A turn ends: still marked for a moment; a new turn within it is no change at all.
        ai(&mut tree).activity = AiActivity::Idle;
        let up = marks.update(&tree, t0 + Duration::from_secs(10));
        assert_eq!(up, MarkUpdate { changed: vec![], again_in: Some(IDLE_AFTER) });
        ai(&mut tree).activity = AiActivity::Working;
        assert!(marks.update(&tree, t0 + Duration::from_secs(11)).changed.is_empty());

        // Waiting on background work is work; waiting on you is not.
        ai(&mut tree).activity = AiActivity::Background(2);
        assert!(marks.update(&tree, t0 + Duration::from_secs(12)).changed.is_empty());
        ai(&mut tree).activity = AiActivity::Waiting;
        marks.update(&tree, t0 + Duration::from_secs(13));
        assert!(marks.marks(id).working, "not yet");
        assert_eq!(marks.update(&tree, t0 + Duration::from_secs(13) + IDLE_AFTER).changed, [id]);
        assert!(!marks.marks(id).working);

        // A session going on in the background counts too.
        ai(&mut tree).away.push(AiAway { session: "b".into(), activity: AiActivity::Working });
        marks.update(&tree, t0 + Duration::from_secs(20));
        assert!(marks.marks(id).working);
        assert_eq!(marks.busy_count(&tree, id, t0), 1);

        // The bench closes: its marks go.
        let gone = marks.update(&Shed::default(), t0 + Duration::from_secs(21));
        assert_eq!(gone.changed, [id]);
        assert_eq!(marks.marks(id), Marks::NONE);
    }

    #[test]
    fn commands_count_after_a_few_seconds_and_interactive_ones_never() {
        let pane = Pane::new(PaneId::new(), "/".into());
        let mut tree = Shed { benches: vec![bench(vec![Tab::with_pane(pane)])], ..Default::default() };
        let id = tree.benches[0].id;
        let mut marks = MarkTracker::default();
        let t0 = Instant::now();

        tree.benches[0].tabs[0].panes[0].tool = tool(&["cargo", "build"]);
        assert_eq!(marks.update(&tree, t0), MarkUpdate { changed: vec![], again_in: Some(COMMAND_AFTER) });
        // Done in a second: never marked.
        tree.benches[0].tabs[0].panes[0].tool = None;
        assert_eq!(marks.update(&tree, t0 + Duration::from_secs(1)), MarkUpdate::default());

        tree.benches[0].tabs[0].panes[0].tool = tool(&["/usr/bin/make", "-j8"]);
        marks.update(&tree, t0 + Duration::from_secs(2));
        let up = marks.update(&tree, t0 + Duration::from_secs(4));
        assert_eq!(up.again_in, Some(Duration::from_secs(1)));
        assert_eq!(marks.update(&tree, t0 + Duration::from_secs(5)).changed, [id]);
        assert_eq!(marks.busy_count(&tree, id, t0 + Duration::from_secs(5)), 1);

        // The next command of the same line (`make && npm test`) goes on with it.
        tree.benches[0].tabs[0].panes[0].tool = tool(&["npm", "test"]);
        assert_eq!(marks.update(&tree, t0 + Duration::from_secs(6)), MarkUpdate::default());
        assert!(marks.marks(id).working);

        for argv in [&["vim", "notes.md"][..], &["-zsh"], &["less", "log"], &["python3"], &["ssh", "box"], &["claude"]] {
            assert!(!counts_as_work(&Tool { argv: argv.iter().map(|s| s.to_string()).collect() }), "{argv:?}");
        }
        assert!(counts_as_work(&Tool { argv: vec!["python3".into(), "train.py".into()] }));

        // The pane's AI prompt asking is work at once.
        tree.benches[0].tabs[0].panes[0].tool = None;
        tree.benches[0].tabs[0].panes[0].ai = Some(shed_model::AiState::Asking("list files".into()));
        assert!(marks.update(&tree, t0 + Duration::from_secs(20)).changed.is_empty());
        assert!(marks.marks(id).working);
    }

    #[test]
    fn parked_benches_are_marked_while_they_run() {
        let mut tree = Shed { benches: vec![bench(vec![Tab::ai("/tmp".into())])], ..Default::default() };
        let id = tree.benches[0].id;
        let mut marks = MarkTracker::default();
        let t0 = Instant::now();
        tree.benches[0].parked = true;
        assert_eq!(marks.update(&tree, t0).changed, [id]);
        assert_eq!(marks.marks(id), Marks { working: false, parked: true });
        ai(&mut tree).activity = AiActivity::Working;
        marks.update(&tree, t0);
        assert_eq!(marks.marks(id), Marks { working: true, parked: true });
        tree.benches[0].parked = false;
        assert_eq!(marks.update(&tree, t0).changed, [id]);
        assert_eq!(marks.marks(id), Marks { working: true, parked: false });
    }
}

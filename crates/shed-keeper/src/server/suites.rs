//! Suites (`shed_model::suites`): the keeper keeps them in the tree, saved
//! in `suites.toml`, and the suite switched to last in `session.toml`.
//! Switching closes the running benches outside the suite, as closing a
//! bench does, and opens its closed ones as opening a closed bench does;
//! asking first is the client's.

use std::sync::Arc;

use shed_model::suites::{self, SuiteEdit};
use shed_model::BenchId;
use shed_proto::{ClientKind, KeeperMsg};
use tracing::{info, warn};

use super::{ClientId, Keeper, State, session_of};

impl Keeper {
    /// Makes, renames, moves or deletes a suite, or changes its benches.
    pub(super) fn edit_suite(&self, client: ClientId, edit: SuiteEdit) {
        let mut st = self.lock();
        // Benches added must be there, running or saved.
        if let SuiteEdit::New { benches, .. } | SuiteEdit::Add { benches, .. } = &edit
            && let Some(missing) = benches.iter().find(|b| !self.bench_exists(&st, b))
        {
            st.send(client, KeeperMsg::Error(format!("no bench named {missing:?}")));
            return;
        }
        let was = st.tree.suite.clone();
        let tree = &mut st.tree;
        match suites::apply(&mut tree.suites, &mut tree.suite, edit) {
            Ok(done) => {
                self.save_suites(&st);
                if st.tree.suite != was {
                    self.save_session_now(&st);
                }
                st.broadcast_tree();
                st.send(client, KeeperMsg::Done(done));
            }
            Err(e) => st.send(client, KeeperMsg::Error(e)),
        }
    }

    fn bench_exists(&self, st: &State, name: &str) -> bool {
        st.tree.benches.iter().any(|b| b.name == name) || self.cfg.store.as_ref().is_some_and(|s| s.exists(name))
    }

    /// A bench was renamed (`old` to `new`): its suites follow.
    pub(super) fn bench_renamed(&self, st: &mut State, old: &str, new: &str) {
        if suites::rename_bench(&mut st.tree.suites, old, new) {
            self.save_suites(st);
            st.broadcast_tree();
        }
    }

    /// A bench was deleted: no suite lists it any more.
    pub(super) fn bench_deleted(&self, st: &mut State, name: &str) {
        if suites::drop_bench(&mut st.tree.suites, name) {
            self.save_suites(st);
            st.broadcast_tree();
        }
    }

    pub(super) fn save_suites(&self, st: &State) {
        if let Some(store) = &self.cfg.store
            && let Err(e) = store.save_suites(&st.tree.suites)
        {
            warn!("cannot save the suites: {e}");
        }
    }

    /// Writes `session.toml` now (the current suite changed), unless Shed
    /// is closing, whose session was recorded as it began.
    pub(super) fn save_session_now(&self, st: &State) {
        if self.quitting.load(std::sync::atomic::Ordering::SeqCst) {
            return;
        }
        if let Some(store) = &self.cfg.store
            && let Err(e) = store.save_session(&session_of(st), st.tree.suite.as_deref())
        {
            warn!("cannot save the session: {e}");
        }
    }

    /// Switches to `suite` (`None`: all benches, which closes nothing).
    /// Running benches outside it close as `CloseBench` closes them; its
    /// closed benches open as opening a closed bench does (quietly unless
    /// `start_on_open`), parked ones too; its hidden ones get a window.
    /// Benches in it that run stay as they are.
    pub(super) fn switch_suite(self: &Arc<Self>, client: ClientId, suite: Option<String>) {
        let mut st = self.lock();
        let Some(name) = suite else {
            st.tree.suite = None;
            self.save_session_now(&st);
            st.broadcast_tree();
            st.send(client, KeeperMsg::Done("all benches: no suite".into()));
            return;
        };
        let Some(target) = suites::find(&st.tree.suites, &name).cloned() else {
            st.send(client, KeeperMsg::Error(format!("no suite named {name:?}")));
            return;
        };
        let close: Vec<(BenchId, String)> = st.tree.closed_by_switch(Some(&target)).iter().map(|b| (b.id, b.name.clone())).collect();
        st.tree.suite = Some(name.clone());
        let quiet = !st.config.start_on_open;
        let (mut opened, mut show, mut problems) = (Vec::new(), Vec::new(), Vec::new());
        for bench in &target.benches {
            let running = st.tree.benches.iter().find(|b| &b.name == bench).map(|b| (b.id, b.closing));
            match running {
                Some((_, true)) => problems.push(format!("{bench} is still closing")),
                Some((id, false)) => {
                    if !st.shown.contains(&id) {
                        show.push(id);
                    }
                }
                None => match self.load_bench(&mut st, bench, quiet) {
                    Ok(id) => {
                        opened.push(bench.as_str());
                        show.push(id);
                    }
                    Err(e) => problems.push(format!("cannot open {bench}: {e}")),
                },
            }
        }
        st.broadcast_tree();
        // A terminal client shows its list of benches; a window process
        // (this one, or the one that shows what others ask for) gives the
        // benches windows, and the Shed window comes forward when it asked.
        let kind = st.clients.get(&client).map(|c| c.kind);
        if kind == Some(ClientKind::Tui) {
            st.send(client, KeeperMsg::ShowShed);
        } else if let Some(window) = st.show_client(client) {
            for bench in &show {
                st.send(window, KeeperMsg::Show { bench: *bench });
            }
            if matches!(kind, Some(ClientKind::Window | ClientKind::Remote)) {
                st.send(window, KeeperMsg::ShowShed);
            }
        }
        self.save_session_now(&st);
        let closing: Vec<&str> = close.iter().map(|(_, n)| n.as_str()).collect();
        let mut done = format!("switched to {name}");
        if !closing.is_empty() {
            done.push_str(&format!("; closing {}", suites::names_list(&closing)));
        }
        if !opened.is_empty() {
            done.push_str(&format!("; opened {}", suites::names_list(&opened)));
        }
        for p in &problems {
            done.push_str(&format!("; {p}"));
        }
        info!(suite = %name, closing = close.len(), opened = opened.len(), "switched suite");
        st.send(client, KeeperMsg::Done(done));
        drop(st);
        for (bench, _) in close {
            tokio::spawn(self.clone().close_bench(bench));
        }
    }
}

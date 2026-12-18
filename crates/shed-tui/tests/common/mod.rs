//! The harness of the terminal interface's tests: a real keeper (in this
//! process, with real bash), the app driven through its events and drawn on
//! ratatui's test backend: no terminal is touched.
#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::crossterm::event::{Event as TermEvent, KeyCode, KeyEvent, KeyModifiers};
use shed_keeper::{Keeper, KeeperConfig};
use shed_proto::ClientKind;
use shed_tui::{App, Event, Options};

pub fn bash() -> PathBuf {
    if let Some(path) = std::env::var_os("SHED_TEST_BASH") {
        return path.into();
    }
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path).map(|d| d.join("bash")).find(|p| p.is_file()).unwrap_or_else(|| "/bin/bash".into())
}

/// A keeper with real bash in `dir`; returns its socket.
pub fn start_keeper(dir: &Path) -> PathBuf {
    let home = dir.join("home");
    std::fs::create_dir_all(&home).unwrap();
    let socket = dir.join("keeper.sock");
    let cfg = KeeperConfig {
        socket: socket.clone(),
        config_file: dir.join("shed.toml"),
        shell: Some(bash()),
        home: home.clone(),
        exit_when_idle: false,
        desktop_idle: false,
        logbook: Some(dir.join("state/logbook.sqlite")),
        state_dir: dir.join("state"),
        shed_bin: None,
        env: vec![("HOME".into(), home.into()), ("PS1".into(), "$ ".into())],
        store: Some(shed_save::Store::new(dir.join("benches"))),
        desktop: None,
        aliases_file: dir.join("aliases.toml"),
        link_secret: None,
        link_log: dir.join("link.log"),
    };
    let listen = socket.clone();
    std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
        rt.block_on(async move {
            let listener = shed_keeper::bind_socket(&listen).unwrap();
            Keeper::new(cfg).serve(listener).await.unwrap();
        });
    });
    socket
}

pub struct Harness {
    pub app: App,
    pub events: mpsc::Receiver<Event>,
    pub term: Terminal<TestBackend>,
}

impl Harness {
    pub fn new(dir: &Path) -> Harness {
        let socket = start_keeper(dir);
        let deadline = Instant::now() + Duration::from_secs(5);
        let (conn, frames) = loop {
            match shed_client::keeper_conn::connect_at(&socket, ClientKind::Tui) {
                Ok(c) => break c,
                Err(_) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(20)),
                Err(e) => panic!("no keeper: {e}"),
            }
        };
        let (tx, events) = mpsc::channel();
        let forward = tx.clone();
        std::thread::spawn(move || {
            while let Ok(frame) = frames.recv_blocking() {
                if forward.send(Event::Keeper(Box::new(frame))).is_err() {
                    return;
                }
            }
        });
        let options = Options { config: Default::default(), logbook: dir.join("state/logbook.sqlite"), dark: true, no_color: false };
        let app = App::new(conn, tx, options);
        Harness { app, events, term: Terminal::new(TestBackend::new(100, 30)).unwrap() }
    }

    /// Handles events (drawing after each batch, as the terminal would)
    /// until `ok` holds.
    pub fn until(&mut self, what: &str, ok: impl Fn(&App) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            self.draw();
            if ok(&self.app) {
                return;
            }
            let left = deadline.saturating_duration_since(Instant::now());
            assert!(!left.is_zero(), "timed out waiting for {what}");
            if let Ok(ev) = self.events.recv_timeout(left.min(Duration::from_millis(200))) {
                self.app.handle(ev);
                while let Ok(ev) = self.events.try_recv() {
                    self.app.handle(ev);
                }
            }
        }
    }

    /// Handles events until the drawn screen shows `needle`.
    pub fn until_screen(&mut self, needle: &str) {
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            self.draw();
            if self.screen_text().contains(needle) {
                return;
            }
            assert!(Instant::now() < deadline, "timed out waiting for {needle:?} on:\n{}", self.screen_text());
            if let Ok(ev) = self.events.recv_timeout(Duration::from_millis(100)) {
                self.app.handle(ev);
                while let Ok(ev) = self.events.try_recv() {
                    self.app.handle(ev);
                }
            }
        }
    }

    pub fn draw(&mut self) {
        let app = &mut self.app;
        self.term.draw(|f| app.render(f)).unwrap();
    }

    pub fn key(&mut self, code: KeyCode, mods: KeyModifiers) {
        self.app.handle(Event::Term(TermEvent::Key(KeyEvent::new(code, mods))));
    }

    pub fn type_text(&mut self, text: &str) {
        for c in text.chars() {
            match c {
                '\n' => self.key(KeyCode::Enter, KeyModifiers::NONE),
                c => self.key(KeyCode::Char(c), KeyModifiers::NONE),
            }
        }
    }

    pub fn screen_text(&self) -> String {
        let buf = self.term.backend().buffer();
        let area = buf.area;
        (0..area.height).map(|y| (0..area.width).map(|x| buf[(x, y)].symbol()).collect::<String>()).collect::<Vec<_>>().join("\n")
    }
}

pub fn tabs(app: &App) -> usize {
    app.current_bench().map_or(0, |b| b.tabs.len())
}


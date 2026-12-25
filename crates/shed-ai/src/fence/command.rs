//! The paths a shell command names, for the fence where no sandbox runs
//! commands (`super::judge`).
//!
//! The command is read as a shell reads it, roughly: words and quotes,
//! `cd` (each command is looked at in the folder it runs in), subshells,
//! `$(…)`, here-documents. What is a command's data rather than a path (a
//! commit message, a pattern to search for, a file's text written by `cat`)
//! is left alone; code given to an interpreter is searched for paths that
//! are there. It is a look at what the command says, not a sandbox: a path
//! put together as it runs is not seen.

use std::path::{Component, Path, PathBuf};

use super::{glob_root, resolve};

/// How deep commands within commands are read.
const DEEPEST: usize = 16;

/// A path a command names: resolved, and as the command has it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Named {
    pub path: PathBuf,
    pub raw: String,
}

/// The paths `command` names, run in `cwd`: those into the home folder,
/// absolute ones, those that climb (`..`), and the folders it goes into.
pub fn paths(command: &str, cwd: &Path, home: &Path) -> Vec<Named> {
    let mut found = Vec::new();
    read(command, Some(cwd.to_path_buf()), home, 0, &mut found);
    found
}

fn read(command: &str, dir: Option<PathBuf>, home: &Path, depth: usize, found: &mut Vec<Named>) {
    let mut r = Reader { c: command.chars().collect(), i: 0, home, depth, cmds: Vec::new(), waiting: Vec::new(), found };
    if depth >= DEEPEST {
        return r.text(command, dir.as_deref());
    }
    r.list(dir, false);
    r.bodies();
    for cmd in std::mem::take(&mut r.cmds) {
        r.look(&cmd);
    }
}

#[derive(Clone, Debug, Default)]
struct Word {
    text: String,
    quoted: bool,
}

/// A simple command.
#[derive(Debug, Default)]
struct Cmd {
    words: Vec<Word>,
    /// Files its input and output go to.
    files: Vec<Word>,
    /// Its here-documents and here-strings.
    input: Vec<String>,
    /// Its output goes to another command.
    piped: bool,
    /// The folder it runs in; `None`: not known (`cd "$X"`).
    dir: Option<PathBuf>,
}

/// A here-document whose text comes after the line.
struct Waiting {
    end: String,
    quoted: bool,
    strip: bool,
    cmd: usize,
}

/// What ends a command.
#[derive(Clone, Copy, PartialEq)]
enum Sep {
    Semi,
    And,
    Pipe,
    Background,
}

/// The folder a list of commands is in, and what to go back to: a
/// pipeline's and a background command's `cd` do not last.
struct Place {
    now: Option<PathBuf>,
    list: Option<PathBuf>,
    pipe: Option<PathBuf>,
    piped: bool,
    before: Option<PathBuf>,
    pushed: Vec<Option<PathBuf>>,
}

struct Reader<'a> {
    c: Vec<char>,
    i: usize,
    home: &'a Path,
    depth: usize,
    cmds: Vec<Cmd>,
    waiting: Vec<Waiting>,
    found: &'a mut Vec<Named>,
}

impl Reader<'_> {
    fn at(&self, n: usize) -> Option<char> {
        self.c.get(self.i + n).copied()
    }

    /// Commands up to the end, or (`nested`) to the `)` that closes them.
    fn list(&mut self, dir: Option<PathBuf>, nested: bool) {
        if self.depth >= DEEPEST {
            let rest: String = self.c[self.i..].iter().collect();
            self.i = self.c.len();
            return self.text(&rest, dir.as_deref());
        }
        self.depth += 1;
        self.commands(dir, nested);
        self.depth -= 1;
    }

    fn commands(&mut self, dir: Option<PathBuf>, nested: bool) {
        let mut place = Place { now: dir.clone(), list: dir.clone(), pipe: dir, piped: false, before: None, pushed: Vec::new() };
        let mut cur = self.start();
        loop {
            let Some(c) = self.at(0) else {
                self.end(cur, Sep::Semi, &mut place);
                return;
            };
            let next = self.at(1);
            match c {
                '\n' => {
                    self.i += 1;
                    self.end(cur, Sep::Semi, &mut place);
                    self.bodies();
                    cur = self.start();
                }
                _ if c.is_whitespace() => self.i += 1,
                '\\' if next == Some('\n') => self.i += 2,
                '#' => {
                    while self.at(0).is_some_and(|c| c != '\n') {
                        self.i += 1;
                    }
                }
                ';' => {
                    self.i += 1;
                    self.end(cur, Sep::Semi, &mut place);
                    cur = self.start();
                }
                '&' if next == Some('>') => {
                    self.i += 1;
                    self.redirect(cur, &place);
                }
                '&' | '|' => {
                    let sep = match (c, next) {
                        (_, Some(n)) if n == c => Sep::And,
                        ('&', _) => Sep::Background,
                        _ => Sep::Pipe,
                    };
                    self.i += if sep == Sep::And || (c == '|' && next == Some('&')) { 2 } else { 1 };
                    self.end(cur, sep, &mut place);
                    cur = self.start();
                }
                '(' if next == Some(')') => self.i += 2,
                '(' => {
                    self.i += 1;
                    self.list(place.now.clone(), true);
                }
                ')' => {
                    self.i += 1;
                    self.end(cur, Sep::Semi, &mut place);
                    if nested {
                        return;
                    }
                    cur = self.start();
                }
                '<' | '>' => self.redirect(cur, &place),
                _ => {
                    let word = self.word(place.now.as_deref());
                    // `2>file`: the number goes with the `>`.
                    let number = !word.quoted && word.text.chars().all(|c| c.is_ascii_digit()) && matches!(self.at(0), Some('<' | '>'));
                    if !number {
                        self.cmds[cur].words.push(word);
                    }
                }
            }
        }
    }

    fn start(&mut self) -> usize {
        self.cmds.push(Cmd::default());
        self.cmds.len() - 1
    }

    /// A command read whole: where it ran, and where those after it run.
    fn end(&mut self, cur: usize, sep: Sep, place: &mut Place) {
        self.cmds[cur].dir = place.now.clone();
        self.cmds[cur].piped = sep == Sep::Pipe;
        let words = std::mem::take(&mut self.cmds[cur].words);
        self.go(&words, place);
        self.cmds[cur].words = words;
        match sep {
            Sep::Pipe => {
                place.now = place.pipe.clone();
                place.piped = true;
                return;
            }
            Sep::Background => place.now = place.list.clone(),
            _ if place.piped => place.now = place.pipe.clone(),
            _ => {}
        }
        place.piped = false;
        place.pipe = place.now.clone();
        if sep != Sep::And {
            place.list = place.now.clone();
        }
    }

    /// `cd`, `pushd` and `popd`: the folder gone into is one it names.
    fn go(&mut self, words: &[Word], place: &mut Place) {
        let words = &words[lead(words)..];
        let Some(name) = words.first().map(|w| w.text.as_str()) else { return };
        if name == "popd" {
            if let Some(dir) = place.pushed.pop() {
                place.now = dir;
            }
            return;
        }
        if !matches!(name, "cd" | "pushd") {
            return;
        }
        let to = words[1..].iter().find(|w| w.text == "-" || !w.text.starts_with('-'));
        let from = place.now.clone();
        place.now = match to.map(|w| w.text.as_str()) {
            Some("-") => place.before.clone(),
            None if name == "pushd" => None,
            to => {
                let raw = to.unwrap_or("~");
                let dir = self.whole(raw, from.as_deref());
                if let Some(path) = &dir {
                    self.found.push(Named { path: path.clone(), raw: raw.to_string() });
                }
                dir
            }
        };
        if name == "pushd" {
            place.pushed.push(from.clone());
        }
        place.before = from;
    }

    /// `<`, `>`, `>>`, `<<`, `<<<`, `<(`, `>&2`: at the first of them.
    fn redirect(&mut self, cur: usize, place: &Place) {
        let c = self.at(0);
        let mut n = 0;
        while self.at(0) == c && n < 3 {
            self.i += 1;
            n += 1;
        }
        let dir = place.now.clone();
        if self.at(0) == Some('(') {
            self.i += 1;
            return self.list(dir, true);
        }
        let strip = c == Some('<') && n == 2 && self.at(0) == Some('-');
        if strip || matches!(self.at(0), Some('&' | '|' | '>')) {
            self.i += 1;
        }
        while matches!(self.at(0), Some(' ' | '\t')) {
            self.i += 1;
        }
        if !self.at(0).is_some_and(|c| !c.is_whitespace() && !";|&()<>".contains(c)) {
            return;
        }
        let word = self.word(dir.as_deref());
        match (c, n) {
            (Some('<'), 2) => self.waiting.push(Waiting { end: word.text, quoted: word.quoted, strip, cmd: cur }),
            (Some('<'), 3) => self.cmds[cur].input.push(word.text),
            _ => self.cmds[cur].files.push(word),
        }
    }

    /// The here-documents of the line just read, up to their ends.
    fn bodies(&mut self) {
        for w in std::mem::take(&mut self.waiting) {
            let mut body = String::new();
            while self.i < self.c.len() {
                let line: String = self.c[self.i..].iter().take_while(|c| **c != '\n').collect();
                self.i = (self.i + line.chars().count() + 1).min(self.c.len());
                if (if w.strip { line.trim_start_matches('\t') } else { &line }) == w.end {
                    break;
                }
                body.push_str(&line);
                body.push('\n');
            }
            // Not quoted (`<<EOF`): the shell runs the `$(…)` in it.
            if !w.quoted {
                let dir = self.cmds[w.cmd].dir.clone();
                let mut inner = Reader { c: body.chars().collect(), i: 0, home: self.home, depth: self.depth + 1, cmds: Vec::new(), waiting: Vec::new(), found: self.found };
                while let Some(c) = inner.at(0) {
                    match c {
                        '\\' => inner.i += 2,
                        '$' | '`' => {
                            inner.dollar(dir.as_deref(), &mut String::new());
                        }
                        _ => inner.i += 1,
                    }
                }
                for cmd in std::mem::take(&mut inner.cmds) {
                    inner.look(&cmd);
                }
            }
            self.cmds[w.cmd].input.push(body);
        }
    }

    /// A word, its quotes taken off.
    fn word(&mut self, dir: Option<&Path>) -> Word {
        let mut w = Word::default();
        while let Some(c) = self.at(0) {
            match c {
                '\'' => {
                    w.quoted = true;
                    self.i += 1;
                    while let Some(c) = self.at(0) {
                        self.i += 1;
                        if c == '\'' {
                            break;
                        }
                        w.text.push(c);
                    }
                }
                '"' => {
                    w.quoted = true;
                    self.i += 1;
                    while let Some(c) = self.at(0) {
                        match c {
                            '"' => {
                                self.i += 1;
                                break;
                            }
                            '\\' => {
                                match self.at(1) {
                                    Some('\n') | None => {}
                                    Some(e) if "\"\\$`".contains(e) => w.text.push(e),
                                    Some(e) => w.text.extend(['\\', e]),
                                }
                                self.i += 2;
                            }
                            '$' | '`' => self.dollar(dir, &mut w.text),
                            _ => {
                                w.text.push(c);
                                self.i += 1;
                            }
                        }
                    }
                }
                '\\' => {
                    if let Some(e) = self.at(1).filter(|e| *e != '\n') {
                        w.text.push(e);
                    }
                    self.i += 2;
                }
                '$' | '`' => self.dollar(dir, &mut w.text),
                _ if c.is_whitespace() || ";|&()<>".contains(c) => break,
                _ => {
                    w.text.push(c);
                    self.i += 1;
                }
            }
        }
        self.i = self.i.min(self.c.len());
        w
    }

    /// `$NAME` and `${NAME}` as `$NAME`; the commands of `$(…)` and
    /// `` `…` `` are read, their output a `$` (not known here).
    fn dollar(&mut self, dir: Option<&Path>, text: &mut String) {
        let dir = dir.map(Path::to_path_buf);
        text.push('$');
        if self.at(0) == Some('`') {
            let mut inside = String::new();
            self.i += 1;
            while let Some(c) = self.at(0) {
                self.i += 1;
                match c {
                    '`' => break,
                    '\\' if self.at(0).is_some_and(|e| "`\\$".contains(e)) => {
                        inside.extend(self.at(0));
                        self.i += 1;
                    }
                    _ => inside.push(c),
                }
            }
            return read(&inside, dir, self.home, self.depth + 1, self.found);
        }
        self.i += 1;
        match self.at(0) {
            // Sums: `$((…))`.
            Some('(') if self.at(1) == Some('(') => {
                let mut open = 0;
                while let Some(c) = self.at(0) {
                    self.i += 1;
                    open += if c == '(' { 1 } else if c == ')' { -1 } else { 0 };
                    if open == 0 {
                        break;
                    }
                }
            }
            Some('(') => {
                self.i += 1;
                self.list(dir, true);
            }
            Some('{') => {
                self.i += 1;
                let mut name = true;
                while let Some(c) = self.at(0) {
                    self.i += 1;
                    if c == '}' {
                        break;
                    }
                    name &= c.is_alphanumeric() || c == '_';
                    if name {
                        text.push(c);
                    }
                }
            }
            _ => {}
        }
    }

    /// A path the command names as a whole; `None` when it is only known
    /// as the command runs.
    fn whole(&self, raw: &str, dir: Option<&Path>) -> Option<PathBuf> {
        let mut raw = raw.to_string();
        if let Some(rest) = raw.strip_prefix("$PWD").filter(|r| r.is_empty() || r.starts_with('/')) {
            raw = format!("{}{rest}", dir?.display());
        }
        let home = raw == "~" || raw.starts_with("~/") || raw == "$HOME" || raw.starts_with("$HOME/");
        // What a variable adds is not known: the folder before it is.
        let from = if raw.starts_with("$HOME") { 5 } else { 0 };
        if let Some(i) = raw[from..].find('$').map(|i| i + from) {
            let cut = raw[..i].rfind('/')?;
            raw.truncate(cut.max(1));
        }
        let raw = glob_root(&raw);
        match dir {
            _ if home || raw.starts_with('/') => Some(resolve(raw, Path::new("/"), self.home)),
            dir => Some(resolve(raw, dir?, self.home)),
        }
    }

    fn name(&mut self, raw: &str, dir: Option<&Path>) {
        if let Some(path) = self.whole(raw, dir) {
            self.found.push(Named { path, raw: raw.to_string() });
        }
    }

    /// A word that is an argument, or a file read or written.
    fn argument(&mut self, w: &Word, dir: Option<&Path>) {
        let code = w.quoted && w.text.contains(|c: char| c.is_whitespace() || "(){}'\"<>;|&".contains(c));
        if code {
            // A name with spaces in it, or a text.
            if pathlike(&w.text) && !w.text.contains('\n') {
                return self.name(&w.text, dir);
            }
            return self.text(&w.text, dir);
        }
        // `--file=…`, `PATH=…:…`, `HEAD:…`
        for part in w.text.split(['=', ':', ',']).filter(|p| pathlike(p)) {
            self.name(part, dir);
        }
    }

    /// Code or prose: the paths in it that are there (or whose folder is).
    fn text(&mut self, text: &str, dir: Option<&Path>) {
        for piece in text.split(|c: char| c.is_whitespace() || ";|&()<>`=:,{}[]".contains(c)) {
            let part = piece.trim_matches(['\'', '"']);
            if !pathlike(part) {
                continue;
            }
            // `..` alone is a range, a pattern: a folder only in quotes.
            let only_dots = Path::new(part).components().all(|c| c == Component::ParentDir);
            if only_dots && !(piece.starts_with(['\'', '"']) && piece.ends_with(['\'', '"'])) {
                continue;
            }
            let Some(path) = self.whole(part, dir) else { continue };
            let folder = Path::new(part).parent().filter(|p| matches!(p.components().next_back(), Some(Component::Normal(_))));
            let there = path.exists() || (folder.is_some() && path.parent().is_some_and(Path::exists));
            if there {
                self.found.push(Named { path, raw: part.to_string() });
            }
        }
    }

    /// The paths a command names, by what the command does with its words.
    fn look(&mut self, cmd: &Cmd) {
        let mut dir = cmd.dir.clone();
        for f in &cmd.files {
            self.argument(f, dir.as_deref());
        }
        let lead = lead(&cmd.words);
        for w in &cmd.words[..lead] {
            self.argument(w, dir.as_deref());
        }
        let words = &cmd.words[lead..];
        let base = |w: &Word| w.text.rsplit('/').next().unwrap_or("").to_string();
        let mut name = words.first().map(base).unwrap_or_default();
        let mut args = words.get(1..).unwrap_or_default();
        if let Some(w) = words.first() {
            self.argument(w, dir.as_deref());
        }
        // Its folder is another: `git -C dir`, `make -C dir`.
        if matches!(name.as_str(), "git" | "make" | "gmake" | "ninja" | "cargo")
            && let [flag, to, rest @ ..] = args
            && flag.text == "-C"
        {
            self.name(&to.text, dir.as_deref());
            dir = self.whole(&to.text, dir.as_deref());
            args = rest;
        }
        let dir = dir.as_deref();
        let mut sub = "";
        if matches!(name.as_str(), "git" | "gh")
            && let [first, rest @ ..] = args
        {
            sub = first.text.as_str();
            args = rest;
            if sub == "grep" {
                name = "grep".into();
            }
        }
        let shell = matches!(name.as_str(), "sh" | "bash" | "zsh" | "dash" | "ksh");
        // What it is given to read: a script for a shell; a text it only
        // passes on (to a file, to Git), unless another command takes it.
        let passes_on = matches!(name.as_str(), "cat" | "tee" | "git" | "gh" | "echo" | "printf") && !cmd.piped;
        for body in &cmd.input {
            if shell && args.iter().all(|a| a.text.starts_with('-')) {
                read(body, cmd.dir.clone(), self.home, self.depth + 1, self.found);
            } else if !passes_on {
                self.text(body, dir);
            }
        }
        match name.as_str() {
            // `go` looked at where they go.
            "cd" | "pushd" | "popd" => {}
            "eval" => {
                let all = args.iter().map(|a| a.text.as_str()).collect::<Vec<_>>().join(" ");
                read(&all, cmd.dir.clone(), self.home, self.depth + 1, self.found);
            }
            _ if shell => {
                let mut script = false;
                for a in args {
                    if std::mem::take(&mut script) {
                        read(&a.text, cmd.dir.clone(), self.home, self.depth + 1, self.found);
                        continue;
                    }
                    script = a.text.starts_with('-') && !a.text.starts_with("--") && a.text.ends_with('c');
                    self.argument(a, dir);
                }
            }
            "echo" | "printf" => {
                for a in args.iter().filter(|a| cmd.piped || !a.quoted) {
                    self.argument(a, dir);
                }
            }
            "grep" | "egrep" | "fgrep" | "rg" | "ag" | "sed" | "jq" => self.patterns(&name, args, dir),
            "git" | "gh" => {
                let message = matches!(sub, "commit" | "tag" | "notes" | "merge" | "stash" | "pr" | "issue" | "release");
                let mut skip = false;
                for a in args {
                    let t = a.text.as_str();
                    if std::mem::take(&mut skip) || (message && a.quoted && t.starts_with('-')) {
                        continue;
                    }
                    let short = t.starts_with('-') && !t.starts_with("--");
                    skip = message && (matches!(t, "--message" | "--body" | "--title" | "--notes") || (name == "git" && short && t.ends_with('m')) || (name == "gh" && matches!(t, "-b" | "-t" | "-n")));
                    self.argument(a, dir);
                }
            }
            _ => {
                for a in args {
                    self.argument(a, dir);
                }
            }
        }
    }

    /// Commands whose first operand (or `-e`) is a pattern or a script, not
    /// a file.
    fn patterns(&mut self, name: &str, args: &[Word], dir: Option<&Path>) {
        let given = |t: &str| matches!(t, "--regexp" | "--expression" | "--file" | "--from-file") || t.starts_with("--regexp=") || t.starts_with("--expression=") || t.starts_with("--file=");
        let short = |t: &str| t.len() > 1 && t.starts_with('-') && !t.starts_with("--");
        // The pattern comes in an option: every operand is a file.
        let mut had = name != "jq" && args.iter().any(|a| given(&a.text) || (short(&a.text) && a.text.ends_with(['e', 'f'])));
        let mut skip = false;
        for a in args {
            let t = a.text.as_str();
            if std::mem::take(&mut skip) {
                continue;
            }
            if t.starts_with("--regexp=") || t.starts_with("--expression=") {
                continue;
            }
            if t.starts_with('-') && t != "-" {
                // Options taking a word that is no file: `-e PATTERN`, `-A 3`, `-g GLOB`.
                skip = matches!(t, "--regexp" | "--expression" | "--include" | "--exclude" | "--glob" | "--type")
                    || (short(t) && name != "jq" && t.ends_with('e'))
                    || (!matches!(name, "sed" | "jq") && short(t) && t.ends_with(['A', 'B', 'C', 'm', 'g', 't', 'T', 'j', 'M']));
                self.argument(a, dir);
                continue;
            }
            if !std::mem::replace(&mut had, true) {
                continue;
            }
            self.argument(a, dir);
        }
    }
}

/// Whether a word reads as a path into the home folder, from the root, or
/// that climbs.
fn pathlike(w: &str) -> bool {
    w.starts_with('/') || w == "~" || w.starts_with("~/") || w.starts_with("$HOME") || w.starts_with("$PWD") || w == ".." || w.starts_with("../") || w.contains("/../") || w.ends_with("/..")
}

/// Where the command itself starts in its words: after `if`, `FOO=1`,
/// `sudo`, `timeout 10`…
fn lead(words: &[Word]) -> usize {
    let mut i = 0;
    let mut wrapped = false;
    while let Some(w) = words.get(i) {
        let t = w.text.as_str();
        let assigned = t.split_once('=').is_some_and(|(n, _)| !n.is_empty() && n.chars().all(|c| c.is_alphanumeric() || c == '_'));
        let word = matches!(t, "{" | "}" | "!" | "if" | "then" | "else" | "elif" | "fi" | "while" | "until" | "do" | "done" | "time");
        let wrapper = matches!(t, "sudo" | "env" | "nohup" | "command" | "exec" | "nice" | "stdbuf" | "timeout" | "xargs");
        let of_wrapper = wrapped && (t.starts_with('-') || t.starts_with(|c: char| c.is_ascii_digit()));
        if !(assigned || word || wrapper || of_wrapper) {
            break;
        }
        wrapped |= wrapper;
        i += 1;
    }
    i
}

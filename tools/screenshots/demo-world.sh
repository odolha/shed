#!/usr/bin/env bash
# Builds the demo world the docs' screenshots show: a home with a neutral
# prompt, a few projects, and saved benches whose startup commands make
# realistic output. Usage: demo-world.sh <dir>   (wipes <dir> first)
set -euo pipefail
root=${1:?usage: demo-world.sh <dir>}
rm -rf "$root"
home=$root/home
mkdir -p "$home" "$root/xdg/config/shed" "$root/xdg/data/shed/benches" "$root/xdg/state" "$root/run"

# Ubuntu's bash says how to use sudo until this exists.
touch "$home/.sudo_as_admin_successful"
cat > "$home/.bashrc" <<'RC'
PS1='\[\e[1;32m\]you@shed\[\e[0m\]:\[\e[1;34m\]\w\[\e[0m\]\$ '
PROMPT_COMMAND='printf "\e]0;%s\a" "${PWD/#$HOME/\~}"'
alias ll='ls -la'
RC
echo 'theme = "shed-dark"' > "$root/xdg/config/shed/shed.toml"
printf 'gs = "git status --short"\n' > "$root/xdg/config/shed/aliases.toml"

# Projects.
web=$home/projects/board; api=$home/projects/api; infra=$home/projects/infra; docs=$home/projects/docs
mkdir -p "$web/src/components" "$web/public" "$api/src" "$infra/k8s" "$docs/guides"
touch "$web/package.json" "$web/vite.config.ts" "$web/src/main.ts" "$web/src/App.vue" "$web/src/components/"{Header,Sidebar,Board}.vue
touch "$api/Cargo.toml" "$api/src/"{main,routes,db}.rs "$infra/k8s/"{deploy,service,ingress}.yaml "$docs/guides/"{intro,setup}.md
cat > "$web/dev-server.sh" <<'SH'
#!/bin/bash
printf '\n  \e[1;36mdev server\e[0m ready in 412 ms\n\n  \e[32m➜\e[0m  Local:   \e[36mhttp://localhost:5173/\e[0m\n\n'
paths=(/ /assets/main.js /api/users /api/session /favicon.ico /api/boards /api/boards/7)
codes=(200 200 200 304 200 201 200)
while true; do
  i=$((RANDOM % 7))
  printf '\e[2m%s\e[0m  \e[32m%s\e[0m  %-18s \e[2m%3d ms\e[0m\n' "$(date +%H:%M:%S)" "${codes[$i]}" "${paths[$i]}" $((RANDOM % 90 + 3))
  sleep 1.2
done
SH
cat > "$infra/rollout.sh" <<'SH'
#!/bin/bash
printf 'Waiting for deployment "web" rollout to finish: 2 of 3 updated replicas are available...\n'
printf 'deployment "web" successfully rolled out\n'
SH
chmod +x "$infra/rollout.sh"
cat > "$api/watch.sh" <<'SH'
#!/bin/bash
while true; do
  clear
  printf '\e[1;32m   Compiling\e[0m api v0.4.0 (~/projects/api)\n\e[1;32m    Finished\e[0m test profile in 2.31s\n\e[1;32m     Running\e[0m unittests src/main.rs\n\nrunning 24 tests\n'
  for t in routes::list_users routes::create_board routes::auth_expired db::migrations db::pool_reuse; do printf 'test %-28s ... \e[32mok\e[0m\n' "$t"; done
  printf '\ntest result: \e[32mok\e[0m. 24 passed; 0 failed; 0 ignored; finished in 0.84s\n\n\e[2m[watching src/ for changes]\e[0m\n'
  sleep 30
done
SH
chmod +x "$web/dev-server.sh" "$api/watch.sh"
( cd "$web" && git init -q && git config user.email you@shed && git config user.name you &&
  for m in "Scaffold the app" "Add the board view" "Sidebar with projects" "Fix drag and drop on Firefox" "Dark mode"; do
    echo "$m" >> CHANGELOG; git add -A && git commit -qm "$m"; done )

uuid() { python3 -c 'import uuid; print(uuid.uuid4())'; }
bench() { # name color cwd tabs-toml
  cat > "$root/xdg/data/shed/benches/$1.toml" <<TOML
name = "$1"
id = "$(uuid)"
launcher = "$1"
color = "$2"
cwd = "$3"
saved = "2026-11-01T09:30:00Z"
active_tab = 0
$4
TOML
}
tab() { # name layout tags panes...   (tags: TOML inline array or empty)
  printf '\n[[tabs]]\nid = "%s"\nname = "%s"\nlayout = "%s"\nactive_pane = 0\n%s\n' "$(uuid)" "$1" "$2" "$3"
}
pane() { # cwd startup...   (ID, READY and AFTER from the environment, if set)
  local cwd=$1; shift
  local cmds=""; for c in "$@"; do cmds+="\"$c\", "; done
  printf '\n[[tabs.panes]]\nid = "%s"\ncwd = "%s"\nstartup = [%s]\n' "${ID:-$(uuid)}" "$cwd" "${cmds%, }"
  [ -n "${READY:-}" ] && printf 'ready_when = "%s"\n' "$READY"
  [ -n "${AFTER:-}" ] && printf 'after = ["%s"]\n' "$AFTER"
  return 0
}
# The board's README, as its project tab's Markdown View draws it: a
# diagram, a table, math, a task list, a picture (drawn here), a footnote.
mkdir -p "$web/docs"
python3 - "$web/docs/columns.png" <<'PY'
import sys
from PIL import Image, ImageDraw
im = Image.new("RGB", (720, 200), (37, 41, 51))
d = ImageDraw.Draw(im)
for i, (name, cards) in enumerate([("To do", 3), ("Doing", 2), ("Done", 4)]):
    x = 20 + i * 235
    d.rounded_rectangle((x, 20, x + 215, 180), 10, fill=(48, 54, 66))
    d.text((x + 14, 30), name, fill=(220, 224, 232))
    for c in range(cards):
        d.rounded_rectangle((x + 12, 54 + c * 30, x + 203, 78 + c * 30), 5, fill=(78, 121, 167) if i < 2 else (89, 161, 79))
im.save(sys.argv[1])
PY
cat > "$web/README.md" <<'MD'
# Board

A small **kanban board**: cards in columns, dragged between them, shared by a
link. The web app starts in [src/App.vue](src/App.vue); the API is a project of its own.[^1]

## How it fits together

```mermaid
flowchart LR
  Browser[Web app] -->|REST| API[api]
  API --> DB[(Postgres)]
  API -.->|events| Browser
```

## Endpoints

| Method | Path              | What it does        |
|:-------|:------------------|--------------------:|
| `GET`  | `/api/boards`     | Lists your boards   |
| `POST` | `/api/boards`     | Makes a board       |
| `GET`  | `/api/boards/:id` | One board, its cards |

## Ordering cards

A card's place is the midpoint of its neighbours', so a move writes one row:

$$
p = \frac{p_{\text{above}} + p_{\text{below}}}{2}
$$

## Status

- [x] Columns and cards
- [x] Dark mode
- [ ] Sharing by link

![The board's columns](docs/columns.png)

[^1]: Both run with `./dev-server.sh`.
MD

# Code for the project tabs: the api with changes not committed yet.
cat > "$api/src/routes.rs" <<'RS'
use axum::{extract::Path, Json};

use crate::db::{Board, Pool};

/// Every board the user can see, newest first.
pub async fn list_boards(pool: Pool) -> Json<Vec<Board>> {
    let boards = pool.boards().await.unwrap_or_default();
    Json(boards)
}

/// One board, with its columns and cards.
pub async fn get_board(Path(id): Path<u64>, pool: Pool) -> Option<Json<Board>> {
    pool.board(id).await.map(Json)
}
RS
printf 'pub struct Board { pub id: u64, pub name: String }\npub struct Pool;\n' > "$api/src/db.rs"
printf '[package]\nname = "api"\nversion = "0.4.0"\nedition = "2024"\n' > "$api/Cargo.toml"
( cd "$api" && git init -q -b main && git config user.email you@shed && git config user.name you && git add -A && git commit -qm "Routes for boards" &&
  printf '\n/// A board archived: hidden from lists, kept for history.\npub async fn archive_board(Path(id): Path<u64>, pool: Pool) -> Option<()> {\n    pool.archive(id).await\n}\n' >> src/routes.rs &&
  printf 'pub fn archive(&self, id: u64) {}\n' >> src/db.rs && touch src/archive.rs )
printf '# Setup\n\nInstall the tools, then run `./dev.sh`.\n' > "$docs/guides/setup.md"
# The docs as Claude left them after the session: from before it, a pushed
# commit; in its first turn, one pushed; in the second, one committed and a
# change not staged on top; and a change someone else staged meanwhile (for
# the review). Git's record of the first is backdated to before the session.
# As each turn began, the keeper's snapshot of the folder (`snap`: HEAD and
# a tree of every file, made with a temporary index, as Shed makes them).
snap() { local idx; idx=$(mktemp -u); cp .git/index "$idx" && GIT_INDEX_FILE=$idx git add -A && echo "$(git rev-parse HEAD) $(GIT_INDEX_FILE=$idx git write-tree)"; rm -f "$idx"; }
mkdir -p "$root/remotes" && git init -q --bare -b main "$root/remotes/docs.git"
printf '# Introduction\n\nWhat the board is, and who it is for.\n' > "$docs/guides/intro.md"
( cd "$docs" && git init -q -b main && git config user.email you@shed && git config user.name you &&
  git remote add origin "$root/remotes/docs.git" && git add -A && git commit -qm "Guides" && git push -q -u origin main 2>/dev/null &&
  old=$(( $(date +%s) - 7200 )) && sed -i -E "s/> [0-9]+ ([+-][0-9]{4})/> $old \1/" .git/logs/HEAD .git/logs/refs/heads/main &&
  snap > "$root/snap-1" &&
  printf '# Setup\n\n## 1. Get the code\n\n```sh\ngit clone git@example.com:you/board.git\n```\n\n## 2. Install the tools\n\nNode 22 and Rust, pinned in `rust-toolchain.toml`.\n\n## 3. Run it\n\n`./dev.sh` starts the API and the web app.\n' > guides/setup.md &&
  git commit -qam "Walk new contributors through the setup" && git push -q 2>/dev/null &&
  snap > "$root/snap-2" &&
  printf '\n## Troubleshooting\n\n- **Port 5173 in use**: `lsof -i :5173`, then stop it.\n- **Old Node**: `node -v` should say 22.\n' >> guides/setup.md &&
  git commit -qam "Add troubleshooting to the setup guide" &&
  printf '# Introduction\n\nWhat the board is, who it is for, and where to start.\n' > guides/intro.md && git add guides/intro.md &&
  printf '\n## 4. Make a first change\n\nA small one, with the tests run before pushing.\n' >> guides/setup.md )

# The website's changelog, which the session also changed (outside the AI
# tab's folder: its review shows it as such).
site=$home/projects/site
mkdir -p "$site" && printf '# Changelog\n\n- Faster startup.\n' > "$site/CHANGELOG.md"
( cd "$site" && git init -q -b main && git config user.email you@shed && git config user.name you && git add -A && git commit -qm "Changelog" &&
  old=$(( $(date +%s) - 7200 )) && sed -i -E "s/> [0-9]+ ([+-][0-9]{4})/> $old \1/" .git/logs/HEAD .git/logs/refs/heads/main &&
  printf '# Changelog\n\n- A setup guide for new contributors, with troubleshooting.\n- Faster startup.\n' > CHANGELOG.md )

# A Claude Code session for the docs bench's AI tab, as Claude Code keeps them
# (in this demo home, so no real session is touched).
session=$(uuid) said1=$(uuid) said2=$(uuid)
mkdir -p "$home/.claude/projects/$(printf '%s' "$docs" | tr -c 'a-zA-Z0-9\n' '-')"
python3 - "$home/.claude/projects/$(printf '%s' "$docs" | tr -c 'a-zA-Z0-9\n' '-')/$session.jsonl" "$session" "$docs" "$said1" "$said2" <<'PY'
import json, sys, time, uuid
out, sid, folder, said1, said2 = sys.argv[1:6]
t = time.time() - 25 * 60
recs, last = [{"type": "ai-title", "aiTitle": "Setup guide for new contributors", "sessionId": sid}], None
def stamp():
    global t
    t += 40
    return time.strftime("%Y-%m-%dT%H:%M:%S.000Z", time.gmtime(t))
def add(kind, content, id=None, **extra):
    global last
    u = id or str(uuid.uuid4())
    msg = {"role": kind, "content": content}
    if kind == "assistant":
        msg.update({"id": "msg_" + u[:8], "model": "claude-opus-5-5", "usage": {"input_tokens": 9, "cache_read_input_tokens": 61200, "output_tokens": 420}})
    recs.append({"type": kind, "uuid": u, "parentUuid": last, "timestamp": stamp(), "sessionId": sid, "cwd": folder, "gitBranch": "main", "message": msg, **extra})
    last = u
def tool(name, inp, result):
    tid = "toolu_" + str(uuid.uuid4())[:8]
    add("assistant", [{"type": "tool_use", "id": tid, "name": name, "input": inp}])
    add("user", [{"type": "tool_result", "tool_use_id": tid, "content": result}])
add("user", "The setup guide only says to run ./dev.sh. Make it walk a new contributor through everything, from cloning to a first change.", id=said1)
add("assistant", [{"type": "text", "text": "I'll look at what the project needs first."}])
tool("Bash", {"command": "ls guides && cat guides/setup.md"}, "intro.md\nsetup.md\n# Setup\n\nInstall the tools, then run `./dev.sh`.")
tool("Read", {"file_path": folder + "/guides/intro.md"}, "1\t# Introduction")
# A sub-agent that tried the guide's commands (its own record is in
# <session>/subagents/, as Claude Code keeps it), and a command left running
# in the background, whose end Claude Code notes.
aid, atid, btid = "a" + uuid.uuid4().hex[:16], "toolu_" + uuid.uuid4().hex[:8], "toolu_" + uuid.uuid4().hex[:8]
add("assistant", [{"type": "tool_use", "id": atid, "name": "Agent", "input": {"description": "Try the setup commands", "subagent_type": "general-purpose", "prompt": "Run each command in guides/setup.md in a scratch clone, and say which fail and why."}}])
sub, sub_last = [], None
def sub_add(kind, content):
    global sub_last
    u = str(uuid.uuid4())
    msg = {"role": kind, "content": content}
    if kind == "assistant":
        msg.update({"id": "msg_" + u[:8], "model": "claude-opus-5-5"})
    sub.append({"type": kind, "uuid": u, "parentUuid": sub_last, "isSidechain": True, "agentId": aid, "timestamp": stamp(), "sessionId": sid, "cwd": folder, "message": msg})
    sub_last = u
def sub_tool(name, inp, result):
    tid = "toolu_" + uuid.uuid4().hex[:8]
    sub_add("assistant", [{"type": "tool_use", "id": tid, "name": name, "input": inp}])
    sub_add("user", [{"type": "tool_result", "tool_use_id": tid, "content": result}])
sub_add("user", "Run each command in guides/setup.md in a scratch clone, and say which fail and why.")
sub_tool("Bash", {"command": "git clone -q ~/projects/board /tmp/board-try && cd /tmp/board-try"}, "")
sub_tool("Read", {"file_path": folder + "/guides/setup.md"}, "1\t# Setup\n2\t\n3\tInstall the tools, then run `./dev.sh`.")
sub_tool("Bash", {"command": "node -v"}, "v20.11.0")
sub_add("assistant", [{"type": "text", "text": "Node is 20 here; the app wants 22. Trying `./dev.sh` anyway."}])
sub_tool("Bash", {"command": "./dev.sh --check"}, "error: Node 22 or later is needed (found 20.11.0)")
add("user", [{"type": "tool_result", "tool_use_id": atid, "content": [{"type": "text", "text": "Every command works on a fresh clone except `./dev.sh`, which stops at once: it needs **Node 22**, and says so. The guide should name the version.\nagentId: " + aid}]}],
    toolUseResult={"status": "completed", "agentId": aid, "totalDurationMs": 95000, "totalToolUseCount": 4, "totalTokens": 23100})
add("assistant", [{"type": "tool_use", "id": btid, "name": "Bash", "input": {"command": "./dev.sh", "description": "Start the app as the guide says", "run_in_background": True}}])
add("user", [{"type": "tool_result", "tool_use_id": btid, "content": "Command running in background with ID: b4x9k2. Output is being written to: /tmp/claude/tasks/b4x9k2.output."}], toolUseResult={"backgroundTaskId": "b4x9k2"})
add("user", "<task-notification>\n<task-id>b4x9k2</task-id>\n<tool-use-id>" + btid + "</tool-use-id>\n<status>completed</status>\n<summary>Background command \"Start the app as the guide says\" completed (exit code 0)</summary>\n</task-notification>", origin={"kind": "task-notification"})
import os
os.makedirs(os.path.join(os.path.dirname(out), sid, "subagents"), exist_ok=True)
with open(os.path.join(os.path.dirname(out), sid, "subagents", f"agent-{aid}.jsonl"), "w") as f:
    f.writelines(json.dumps(r) + "\n" for r in sub)
with open(os.path.join(os.path.dirname(out), sid, "subagents", f"agent-{aid}.meta.json"), "w") as f:
    json.dump({"agentType": "general-purpose", "description": "Try the setup commands", "toolUseId": atid, "finished": True}, f)
tool("Edit", {"file_path": folder + "/guides/setup.md", "old_string": "Install the tools, then run `./dev.sh`.", "new_string": "## 1. Get the code\n\n```sh\ngit clone git@example.com:you/board.git\n```\n\n## 2. Install the tools\n\n## 3. Run it"}, "The file guides/setup.md has been updated successfully.")
add("assistant", [{"type": "text", "text": "The guide now walks through the whole path in four steps:\n\n1. **Get the code**: clone, and the branches that matter.\n2. **Install the tools**: Node 22 and Rust, with the versions pinned in `rust-toolchain.toml`.\n3. **Run it**: `./dev.sh` starts the API and the web app; the board opens at `localhost:5173`.\n4. **Make a first change**: a small, safe one, with how to run the tests before pushing.\n\n| Step | Takes |\n| --- | --- |\n| Clone and install | about 10 minutes |\n| First run | under a minute |\n\nWant me to add a troubleshooting section for the usual first-run problems?"}])
add("user", "Yes, and keep it short.", id=said2)
tool("Edit", {"file_path": folder + "/guides/setup.md", "old_string": "`./dev.sh` starts the API and the web app.", "new_string": "`./dev.sh` starts the API and the web app.\n\n## Troubleshooting"}, "The file guides/setup.md has been updated successfully.")
# (Relative, so the screenshot shows no demo path.)
tool("Edit", {"file_path": "../site/CHANGELOG.md", "old_string": "- Faster startup.", "new_string": "- A setup guide for new contributors, with troubleshooting.\n- Faster startup."}, "The file CHANGELOG.md has been updated successfully.")
add("assistant", [{"type": "text", "text": "Added **Troubleshooting** at the end of `guides/setup.md`, with the three things that go wrong most: a port already in use, an old Node, and a missing database. Each says how to tell, and the one command that fixes it."}])
with open(out, "w") as f:
    for r in recs:
        f.write(json.dumps(r) + "\n")
PY

# Usage limits as Claude Code last reported them, so the bars show.
mkdir -p "$root/xdg/state/shed"
now=$(date +%s)
printf '{"five_hour":{"used":0.34,"resets":%d},"week":{"used":0.58,"resets":%d},"seen":%d}' $((now + 2*3600 + 600)) $((now + 3*86400 + 5*3600)) "$now" > "$root/xdg/state/shed/ai-limits.json"

# Where each window goes (logical pixels): side by side on a large screen, so
# a display without a window manager shows them all.
place() { printf '\n[window]\nx = %s\ny = %s\nwidth = 1280.0\nheight = 800.0\nstate = "normal"\n' "$1" "$2"; }
printf 'x = 0.0\ny = 0.0\nwidth = 1280.0\nheight = 860.0\nstate = "normal"\n' > "$root/xdg/data/shed/window.toml"

dev=$(uuid)
bench board blue "~/projects/board" "$(tab "dev server" "right 0.55 (0) (1)" ""; ID=$dev READY="ready in" pane "~/projects/board" "clear" "./dev-server.sh"; AFTER=$dev pane "~/projects/board" "clear" "git log --oneline" "ls src/components")$(tab "shell" "0" ""; pane "~/projects/board" "clear" "ls -A")$(printf '\n[[tabs]]\nid = "%s"\nactive_pane = 0\n\n[tabs.project]\nroot = "~/projects/board"\nopen = ["README.md", "src/App.vue"]\n' "$(uuid)")$(place 1300.0 0.0)"
bench api violet "~/projects/api" "$(tab "tests" "0" ""; pane "~/projects/api" "./watch.sh")$(tab "db" "0" 'tags = [{ label = "local", color = "#5FD38D" }]'; pane "~/projects/api" "clear" "ls src")$(printf '\n[[tabs]]\nid = "%s"\nactive_pane = 0\n\n[tabs.project]\nroot = "~/projects/api"\nopen = ["src/db.rs", "src/routes.rs"]\nactive = 1\n' "$(uuid)")$(place 2600.0 0.0)"
sed -i 's/^active_tab = 0$/active_tab = 2/' "$root/xdg/data/shed/benches/api.toml"
bench infra amber "~/projects/infra" "$(tab "prod" "0" 'tags = [{ label = "prod", color = "#F0566A", tint = true }]'; pane "~/projects/infra" "clear" "ls k8s" "./rollout.sh")$(tab "staging" "0" ""; pane "~/projects/infra" "clear" "ls k8s")"
# Put aside: parked benches show quieter, and running ones stay listed.
sed -i 's/^active_tab = 0$/active_tab = 0\nparked = true/' "$root/xdg/data/shed/benches/infra.toml"
docs_ai=$(uuid)
# The AI tab's snapshots of the docs as its two turns began (`snap`).
turn() { # message-id head tree first
  printf '\n[[tabs.ai.snapshots]]\nat = %s\nuuid = "%s"\nsession = "%s"\nprompt = true\nfirst = %s\n\n[[tabs.ai.snapshots.repos]]\nroot = "%s"\nhead = "%s"\ntree = "%s"\n' "$(( $(date +%s) - 1500 ))" "$1" "$session" "$4" "$docs" "$2" "$3"
}
read -r head1 tree1 < "$root/snap-1"; read -r head2 tree2 < "$root/snap-2"; rm "$root/snap-1" "$root/snap-2"
bench docs teal "~/projects/docs" "$(tab "guides" "0" ""; pane "~/projects/docs" "clear" "ls guides")$(printf '\n[[tabs]]\nid = "%s"\nactive_pane = 0\n\n[tabs.ai]\nfolder = "~/projects/docs"\nsession = "%s"\nmode = "auto"\n' "$docs_ai" "$session")$(turn "$said1" "$head1" "$tree1" true; turn "$said2" "$head2" "$tree2" false)$(place 0.0 900.0)"
sed -i 's/^active_tab = 0$/active_tab = 1\nparked = true/' "$root/xdg/data/shed/benches/docs.toml"
# The docs bench's bookmarks: files, a folder, and two messages of its session.
mark() { printf '\n[[bookmarks]]\nid = "%s"\nlabel = "%s"\ncreated = %s\n%b\n' "$(uuid)" "$1" "$now" "$2"; }
{
  mark "setup.md:9" 'kind = "file"\npath = "~/projects/docs/guides/setup.md"\nline = 9'
  mark "intro.md" 'kind = "file"\npath = "~/projects/docs/guides/intro.md"'
  mark "guides" 'kind = "folder"\npath = "~/projects/docs/guides"'
  mark "The setup guide only says to run…" "$(printf 'kind = "message"\ntab = "%s"\nsession = "%s"\nrole = "user"\nexcerpt = "The setup guide only says to run ./dev.sh. Make it walk a new contributor through everything, from cloning to a first change."' "$docs_ai" "$session")"
  mark "Four steps, from cloning to a first change" "$(printf 'kind = "message"\ntab = "%s"\nsession = "%s"\nrole = "assistant"\nexcerpt = "The guide now walks through the whole path in four steps: 1. **Get the code**: clone, and the branches that matter. 2. **Install…"' "$docs_ai" "$session")"
} > "$root/marks.toml"
python3 - "$root/xdg/data/shed/benches/docs.toml" "$root/marks.toml" <<'PY'
import sys
bench, marks = sys.argv[1], open(sys.argv[2]).read()
text = open(bench).read()
# Before the tabs: TOML's arrays of tables go in any order, but keep them together.
at = text.index("\n[[tabs]]")
open(bench, "w").write(text[:at] + marks + text[at:])
PY
rm "$root/marks.toml"
printf '\n[[links]]\nname = "local"\nurl = "http://localhost:5173"\n' >> "$root/xdg/data/shed/benches/board.toml"
# Suites: the product's benches (current, so the Shed window names it) and ops.
printf '[[suites]]\nname = "product"\nbenches = ["board", "api", "docs"]\n\n[[suites]]\nname = "ops"\nbenches = ["infra", "api"]\n' > "$root/xdg/data/shed/suites.toml"
printf 'suite = "product"\nbenches = []\nopen = []\n' > "$root/xdg/data/shed/session.toml"
echo "$root"

# Shed's web app

Shed in a browser, through a nexus (see
[Shed in a browser](../docs/user-guide.md#shed-in-a-browser) and
[Deploying a nexus](../docs/nexus-deploy.md)): the linked
workspaces with their benches, AI tabs, terminals, projects and Git, the
logbook, devices and notifications. Angular 22 (standalone components, signals,
zoneless), with a small UI kit of its own; no other UI library.

![The web app's overview, against the mock](../docs/images/web/overview.png)

## Develop

Node 24.15 or newer (`.nvmrc`), or 22.22.3+.

```sh
npm install
npm run mock     # a pretend nexus on 127.0.0.1:8787 (web/mock)
npm start        # the app on http://localhost:4200, /api proxied to the mock
```

Sign in as `you` with the password `shed`; any six-digit code works but
`000000`. The mock has a workspace `devbox` (two benches: terminals with a tiny
fake shell, an AI tab with a scripted conversation, a sub-agent at work, Claude Code's notes and timers, files attached kept at a pretend path, a project tab with files and
Git, whose README shows Markdown's View, and files that cannot be shown to download or open, `docs/manual.pdf` and a 6 MB `media/intro.mp4`, given in pieces a little slowly so the progress shows; two closed benches; suites `work`, the current one, and `home`: switching to `home` closes `shed` and opens `old-blog`) and an offline `laptop`. A workspace `buildbox` asks to
pair: approve it under Devices by typing its code `K7QF-2M9D`, or reject it
from its row. Its switches:

| Variable | Does |
|---|---|
| `PORT=8799` | another port (change `proxy.conf.json` to match) |
| `MOCK_FRESH=1` | no account yet: prints a `/setup#code=…` link for the first-run setup |
| `MOCK_VIEW=1` | `devbox` allows viewing only |
| `MOCK_LATENCY=300` | every answer comes that many ms late |
| `MOCK_NO_REVIEW=1` | the AI review answers `unsupported` |
| `MOCK_NTFY_TOPIC=https://ntfy.example.com/alerts-shed` | the nexus has a ntfy topic for phones (`PushInfo.ntfyTopic`) |
| `MOCK_STOPPED_AGENTS=1` | the AI tab's spending stop stopped two background agents: Resume Agents or Dismiss them (`held`: the stop still holds; changing it lets go) |

The mock answers `RenderMarkdownPicture` with a pretend diagram (two boxes
and an arrow) or formula in the colours asked for, as a PNG, and refuses a
source starting with `oops` or `not a diagram` (to see how a diagram that
cannot be drawn shows); `HighlightCode` colours Rust, TOML, JSON and Markdown
blocks with its own rules.

Notifications follow the nexus's rule: an AI tab that starts waiting or
finishes a turn is sent live (a toast) while the page is in view; otherwise the
mock logs what it would push. Typing `notify` in the mock's terminal sends a
test one. Security alerts (`security`, from the nexus itself: a sign-in, a
pairing, the password changed…) have no workspace: their toast and the
service worker's notification open `/devices`, and Settings shows them as
always on.

To use a real nexus instead, point `proxy.conf.json` at it (HTTPS: `"secure": true`).

## Build and test

```sh
npm run build        # production build into web/dist/shed-web
npm test             # unit tests (Vitest, through `ng test`)
npm run check:mock   # type-checks the mock against the generated API types
npm run icons        # after changing assets/icons/ui/*.svg: remakes src/ui/icons.ts
```

`dist/shed-web` holds `index.html`, the hashed bundles, `sw.js`, the manifest
and icons. Release builds of `shed-nexus` build the app themselves (in cargo's
build folder, with the Node on `PATH`) and carry these files in the binary;
`web_dir` in `nexus.toml` serves a `dist/shed-web` from disk instead. Either
way the nexus falls back to `index.html` for the app's routes (`/w/…`,
`/devices`, `/settings`, `/login`, `/setup`), caches the hashed bundles for a
year and revalidates the rest. See
[The web app in the nexus](../docs/development.md#the-web-app-in-the-nexus).

## Layout

| Path | What |
|---|---|
| `src/api/gen/api.ts` | The API types, generated from `crates/shed-api` (`cargo run -p shed-codegen`); never edited |
| `src/api/` | `NexusHttp` (HTTP routes, cookie session, `X-Shed-Csrf`), `NexusSocket` (the `/api` WebSocket: requests by id, subscriptions, reconnect), `WorkspacesStore` (signals), `AuthService` and the route guards |
| `src/ui/` | The UI kit: icons, menus (popover layer), dialogs (`<dialog>`, and sheets from the bottom on phones), tooltips, notices, usage limit bars, a thin draggable scrollbar, the viewport above a phone's keyboard (`--vvh`, `--kb`), time formatting |
| `src/i18n/` | `en.json` and `t()` / the `t` pipe |
| `src/app/workspaces/` | The overview: workspaces and their benches |
| `src/app/bench/` | A bench's page: tab bar, new tabs, folder picker, bench actions |
| `src/app/ai/` | AI tabs: conversation (following its end, `follow.ts`), Markdown, permissions and questions, sub-agents and what waits, prompt, the settings sheet, sessions and searching their text, find in the conversation (`find.ts`: what is searched, the matches, their highlights through the CSS Custom Highlight API), review |
| `src/app/terminal/` | Terminals from the screen's text: re-wrapping, keys, key bar |
| `src/app/logbook/`, `project/`, `git/` | The logbook; project tabs (a Markdown file's View: `md-doc.ts` reads it into blocks, `md-view.ts` draws them, diagrams and math drawn by the workspace; downloads: `download.ts`, `downloads-bar.ts`); Git |
| `src/app/setup/`, `login/`, `devices/`, `settings/` | The account, devices (with when a sign-in ends) and pairing, push |
| `public/` | Service worker (push, notification clicks), manifest, icons |
| `mock/` | The pretend nexus |

## Rules

- Signals for state, `OnPush` everywhere, the built-in control flow, no
  NgModules.
- Every string goes through `t()`; keys are flat and dotted by feature.
- No `innerHTML` except Claude's Markdown, and that only through DOMPurify
  (`src/app/ai/markdown.ts`). Markdown files are read into data
  (`project/md-doc.ts`) and their View is built by templates: nothing of a
  file is set as HTML, and only `http(s)`/`mailto` links leave the app. No inline scripts or styles in `index.html`, so a
  strict Content-Security-Policy works: `default-src 'self'; img-src 'self' data:;
  style-src 'self' 'unsafe-inline'; connect-src 'self'` (Angular sets styles
  on elements, hence `unsafe-inline` for styles only).
- Downloads (`project/download.ts`) ask for a file's pieces
  (`ReadFileBytes`, 1 MB each, files up to 2 GB) one after another, the next
  only once the last is written, and stop if the file changes meanwhile (its
  size or last change differ from the first answer's). Where the browser has
  `showSaveFilePicker` (Chrome, Edge) the dialog is asked for in the click and
  the pieces go straight to that file, nothing held in memory; elsewhere they
  are kept in memory and saved as a Blob through a temporary `a[download]`.
  Open shows a file in a new tab from a Blob URL, only for kinds the app
  itself lists by the file's name (`openableType`: PDFs, pictures but SVG,
  sound, video, plain text), with that type whatever the workspace says: a
  `blob:` URL has the app's origin, so HTML, SVG or XML there could run as the
  app. The tab is opened in the click (the browser would block it after the
  download) and shown the file when it is here; if it was blocked, the
  download offers a link instead. Opened files are at most 512 MB (in
  memory). The CSP needs nothing more: downloads are not fetched, and a
  `blob:` document keeps the app's policy, under which Chrome's PDF viewer
  works (`object-src 'none'` included).
- A change that is visible updates `docs/user-guide.md`; a change in the
  API is made in `crates/shed-api` and regenerated, never here.

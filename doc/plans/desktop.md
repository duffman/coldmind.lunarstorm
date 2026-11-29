# Plan: Lunarstorm desktop

Status: **vision and outline.** Branch `feature/desktop`. Builds on `doc/plans/main.md` §5–6 (host,
runtime, native desktop process), `runtime/docs/hosts.md`, and the crates named below. Items marked
*suspected* have no failing test yet.

## 1. Vision

A desktop app is a TypeScript project, described by one `lunar.project.json`, that ships as one
signed file and runs in a small native process with a sandboxed backend:

- **One project, one command line.** `lunar create desktop` → `lunar debug` (window, live reload)
  → `lunar build` (type-checked, signed `.jbn`) → `lunar publish` (a native `.app`/`.exe`/Linux
  folder). Packages come from npm through `lunar add`; the shipped app carries them, `node_modules`
  is never needed at run time.
- **Backend in Lunarstorm, UI in a WebView.** Application logic runs on the Lunarstorm Runtime
  (QuickJS-NG, Node-style builtins), not in the page: it has a budget, a heap limit, and only the
  files and native calls the project grants. The page only renders and forwards input.
- **Forms first, web pages allowed.** The starter is a forms app: a class per window with
  `@outlet` controls, `@action` methods and a `content()` layout, split at build into backend and
  page. An app may instead bring any web frontend and talk to the host through the generated
  `@lunarstorm/api`. Both compile through one desktop compiler into the same package.
- **Small and native.** No bundled browser: the OS WebView (WRY), native menus, trays, dialogs
  (TAO/muda). A release is the `lunarstorm-release` executable plus the attached app package.
- **Every feature provable.** Each user-visible behavior has a check that runs the real binaries
  (`platform/cli/app/scripts/harness.py`), including clicks, once the automation channel (§5.1) exists.

## 2. How it fits the architecture

```
 lunar.project.json  ──lunar build / debug──▶  lunarstorm-desktop-compiler ──▶ <name>.jbn (signed)
   src/app.tsx, src/forms/*.tsx (forms)          ├─ backend: compiled to bytecode by the desktop host's Runtime
   or src/backend + frontend/ (web)              ├─ frontend/**: form pages (pipeline) or the bundled frontend
   dependencies → node_modules (jetpack)         └─ host.json: windows/forms, permissions, limits, menus, trays, timers
                                                                │
         ┌──────────────────────────────────────────────────────┘
         ▼
 lunarstorm-debug <dir>            builds in memory, watches, reloads   (dev)
 lunarstorm-debug --release <jbn>  runs a built package                 (lunar run)
 lunarstorm-release                runs the package attached to itself  (shipped, by lunarstorm-pack)
         │
         ▼  platform/desktop/app (lunarstorm-platform): the native process
 UI thread: TAO event loop, one WRY WebView per window, menus, trays, dialogs, envelope routing
 worker pool (4): clipboard, notification, shell, process          asset store behind a custom protocol
         │  Shell trait (JSON text only)
         ▼  platform/desktop/host (lunarstorm-host-desktop-backend)
 backend thread: Backend<S: Shell>, one Runtime<QuickJs, DesktopHost> per epoch
 modules: @desktop/bridge (serve, setProperty, restored), @desktop/api (native.<ns>.<method>),
          lunarstorm:hostapi/<area> (HostApi; area fs), node:* builtins
```

| layer | crate | role |
|---|---|---|
| project file | `platform/development/crates/project-file` | schema 1: `type: "app"`, `forms`, `backend`, `frontend`, `windows`, `permissions`, `limits`, `menus`, `trays`, `timers`, npm fields |
| templates | `platform/desktop/types` (`app/`) | `lunar create desktop`: the forms starter |
| compiler | `platform/development/crates/desktop-compiler` | the `Target` for `app`; `dev(root)` for the debug binary; `prepare` writes `@lunarstorm/api` and `.lunar/types` (`forms.d.ts`, the host's `.d.ts`) |
| forms split | `toolchain/crates/pipeline` (+ `model`) | `forms::compile`: the unified form → backend module, page, host config; embedded `vcl.js`, `vcl.css`, `forms.ts` |
| frontend API | `platform/development/crates/hostapi-client` | `@lunarstorm/api` from the host's declarations, one member per permitted area |
| native process | `platform/desktop/app` | windows, WebViews, envelope, assets, natives, permissions, dev change table, `Pipeline` |
| backend host | `platform/desktop/host` | the Runtime on its own thread, epochs, budget watchdog, the bridge natives, fs policy |
| packager | `platform/desktop/pack` | attaches the verified `.jbn` to `lunarstorm-release`, signs per OS |
| browser host | `platform/desktop/web` | `lunarstorm-web`: the page in a tab, backend in a Worker (old output dirs only today) |
| commands | `platform/development` | `lunar build/publish/dev`, `run`/`debug` of a project dir, the project screen |

## 3. How Lunarstorm is built for a desktop host

The Runtime was designed to be owned, not to own (`doc/plans/main.md` §5): it holds no host type and
no engine type, and a host gives it everything it may touch. The desktop host uses each part:

- **The `Host` trait, statically bound.** `Runtime<V, H: Host>` calls up only through `H`
  (`runtime/event-loop-runtime/src/host_services_trait.rs`). `DesktopHost`
  (`platform/desktop/host/src/desktop_host_services.rs`) answers with:
  - **policy** `allow(Access)`: fs `Read`/`Write` only under `Program.roots`; `Listen`/`Connect`
    always refused (refusal = `EACCES` in the program);
  - **uncaught errors** go to `Shell::error` and the loop goes on; a script error never ends the app;
  - **`PULSE = true`**: two pulse writes per JS entry, sampled by the `lunarstorm-budget` watchdog;
    an entry running past `Program.budget` is interrupted ("execution budget exceeded");
  - **extensions** `(HostApi<V, Areas>,)`: the host's own API as areas (`fs` today), the same
    declarations `@lunarstorm/api` and `lunar types` are generated from.
- **A loop that never blocks the UI.** The backend has its own thread; the Runtime is `hold`-ing and
  sleeps in the kernel. The UI thread and the worker pool post tasks (`dispatch`, `settle`) straight
  into the Runtime's loop; there is no second queue. Engine handles never leave the backend thread
  (hooks live in a thread-local, cleared before the instance goes).
- **Isolation by epoch.** One Runtime per epoch: a reload or a new package is a new VM instance, so
  heap, jobs, timers and pending native calls of the old backend go with it, and envelopes or call
  results for a retired epoch are dropped (`Backend::load`, `Settler::settle`).
- **Native calls through one gate.** `@desktop/api` → `Shell::native(epoch, call, ns, method, args)`
  → `HostConfig::allows_native` (exact `ns.method` or `ns.*` from `permissions.native`) → UI thread
  (`app`, `window`, `screen`, `menu`, `tray`, `dialog`), inline (`path`, `os`) or the pool
  (`clipboard`, `notification`, `shell`, `process`). Results come back as settled promises.
- **One envelope, one order.** `{version, kind, id, windowId, epoch, method, payload}` carries hello,
  events, property updates, requests, responses, cancels and dev messages through one queue, so
  ordering is queue order. Limits: 1 MiB per message, 16 MiB per call result, 64 calls in flight per
  form, queues of 1024. `setProperty` batches a handler's writes into one envelope per form.
- **Signed packages, verified before the thread sees them.** `.jbn` (`runtime/jbn-package-format`):
  bytecode modules plus resources (`frontend/**`, `host.json`), signed with the project's
  development key or an issued developer key. `Package::open` checks signature, engine
  (`quickjs/rquickjs-…`) and limits; the backend gets a `Code::Package`, or `Code::Text` for dev builds.
- **Dev builds as diffs.** `lunarstorm-debug` runs any compiler behind the `Pipeline` trait and
  reacts to the *difference* between two `BuildOutput`s (`changes.rs`): CSS → `dev.css`, a form
  change → `dev.refresh`, a backend change → new epoch, permissions/application → restart. The
  harness proves an edit to the starter's caption reaches the open window.
- **Same declarations everywhere.** Each native is declared once in Rust (`ModuleDecl`); the
  declaration checks arguments at run time, becomes `.lunar/types/*.d.ts` for `tsc`, and becomes the
  typed `@lunarstorm/api` for the page. The backend, the page and the type check cannot drift.

## 4. Where it stands (proven by `harness.py`, 23 checks)

- `lunar create desktop` writes the forms starter; it builds type-checked; a type error in a form
  fails with TS2322; `lunar run`, `lunar debug` and the packed `.app` open its window and the page
  reaches the backend; a source edit reaches the open window.
- A web-frontend app with an npm package runs from release, from source and packed, with
  `node_modules` gone, reading and writing files through `api.fs`.

## 5. What comes next

### 5.1 Automation channel (first)
A debug-only channel in `lunarstorm-debug`, enabled by an environment variable: a local socket
taking `click <form>.<control>`, `get <form>.<control>.<prop>`, `set …`, `menu <id>`, `close <form>`,
injected as the envelopes a user's input produces. Gives the harness, `driver.sh` and agents real
interaction without the macOS Accessibility permission. Never compiled into `lunarstorm-release`.

### 5.2 Defects to prove or clear
- *Suspected:* every rebuild changes `backend.js` (rolldown embeds a temp path), so every edit
  restarts the backend and loses its state. Test: set state by a click, edit the layout, read the
  state back.
- *Suspected:* `lunarstorm-pack` does not check that `--runtime` matches `--target`.
- The desktop bridge exists twice (`desktop_bridge_natives.rs`, `web/src/worker.js`); generate both
  from one declaration.

### 5.3 Gaps
- `lunar run` on an app takes 16–25 s (a full release build every time): reuse `build/<name>.jbn`
  when it is newer than the sources, as the project screen already judges.
- `lunarstorm-web` only takes old output directories; serve a `lunar.project.json` app from the
  same build.
- `lunar publish` end to end with a test developer key; Windows and Linux packaging checks.
- `hosts.md` still lists the desktop host's extensions as `()`; it installs HostApi.

### 5.4 Product
- A starter that shows the platform: a menu, a file dialog, a second form, a saved setting.
- Windows: several forms, window state kept between runs, trays, timers.
- `lunar create desktop --template forms|web`.

### Order
5.1 → the backend-restart test (5.2) → the rest of 5.2 → 5.3 → 5.4. Each step adds its harness checks.

## 6. Decisions

- **Forms are the primary model** (proposed, not yet confirmed): the starter and the docs lead with
  forms; the web model stays for apps that bring their own frontend.
- The backend always runs on the Lunarstorm Runtime, never in the page; the page gets no fs, net or
  natives except through the host API and the envelope.
- One package format (`.jbn`) for CLI and desktop; `.zebra` archives stay readable but are not written
  for new projects.

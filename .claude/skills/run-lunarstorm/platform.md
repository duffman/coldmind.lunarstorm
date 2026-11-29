# Platform: the owner of the runtime

The platform is everything that **embeds** the runtime and ships an application. That means the
`lunar` command line, the desktop process (windows, WebViews, native calls), the browser host and
the packager. A project is one `lunar.project.json`; `platform/development` compiles it for its
host into a signed `.jbn`.

```
lunar.project.json project --lunar build--------> build/<name>.jbn + build/trust.json (type-checked, signed)
cli project      --lunar run <dir>---> the entry on lunar      --lunar debug <dir>--> DAP on stdio
desktop project  --lunar run <dir>---> lunarstorm-debug --release <jbn> <trust>
desktop project  --lunar debug <dir>-> lunarstorm-debug <dir> (desktop compiler, rebuild + reload on change)
desktop project  --lunar publish-----> lunarstorm-pack: .app / .exe / linux dir with lunarstorm-release + the .jbn attached
old output dir (zebra.json, backend.js, frontend/) --lunarstorm-debug / lunarstorm-web / lunarstorm-pack--> still accepted
```

Packages: `lunar add <pkg>` writes `dependencies` into `lunar.project.json`, installs into
`node_modules` and pins `lunar-lock.json`. `run`/`debug`/`build`/`publish` stop with
`not installed: a, b; run `lunar install`` when a declared package is missing. A packed app
carries its packages in the `.jbn`; it runs with `node_modules` gone.

## `lunar`: the command line (`platform/cli/app`)

`src/main.rs` mounts one package per Cargo feature on `crates/cli-host`. The default features are
all five:

| feature | package (crate) | commands |
|---|---|---|
| `runtime` | `lunarstorm-host-command-line` | `run` (default command; a file, a project dir or a `.jbn`), `debug` (DAP on stdio), `jbn key`, `jbn build`, `types [--out dir]` |
| `build` | `lunarstorm-development` (`platform/development`) | `build [dir] [--release n] [--key f]`, `publish`, `dev`; the project screen (bare `lunar` inside a project) |
| `frontend` | `devtools-cli` | `serve`, `bundle`, `preview`, `transpile` (hidden from the top help) |
| `project` | `lunarstorm-project` (`platform/project`) | `create <cli\|module\|library\|desktop>`, `init`, `new`, `project types/insight/compile/sign` (`project <type> create` = `create`) |
| `packages` | `jetpack` (`toolchain/jetpack`) | `install`, `ci`, `add [-D\|-O]`, `remove`, `list`, each with `--dir`, `--registry` |

The host adds `help`, `describe` (the whole tree as JSON), `completions <bash|zsh>`, `--color`,
`--help` and `--version`.

An unknown word runs `lunarstorm-<word>` from `PATH` (`Cli::external_prefix("lunarstorm")`). A
mounted name always wins: `lunar debug` is never `lunarstorm-debug`, and `lunar build` is never
`lunarstorm-build`. With no `lunarstorm-pack` on `PATH`, `lunar pack` falls through to `run` and
fails with `cannot read pack`.

How a crate adds commands: `crates/cli-contract` (`trait Package`, `Command`, `Arg`,
`Invocation`, zero dependencies). See the `lunarstorm-cli` skill.

## Desktop process (`platform/desktop/app`, crate `lunarstorm-platform`)

- **Binaries.**
  - `lunarstorm-debug <dir>` (`src/bin/debug.rs`): a `lunar.project.json` dir is built by the desktop compiler and rebuilt on change; any other dir is read as an old output dir and only watched (80 ms debounce).
  - `lunarstorm-debug --release <app.jbn> <trust.json>`: runs a built package exactly as `lunarstorm-release` runs it once attached (what `lunar run` does for a desktop project).
  - `lunarstorm-release` runs the app package (or legacy archive) attached to its own executable.
- **Threads.**
  - UI: tao, wry, muda menus, tray, dialogs. All routing happens here.
  - The backend thread, in `platform/desktop/host`.
  - A 4-thread pool.
- **Native calls** `native.<ns>.<method>` (`src/native.rs`).

  | namespaces | run on |
  |---|---|
  | `app`, `window`, `screen`, `menu`, `tray`, `dialog` | UI thread |
  | `path`, `os` | inline |
  | `clipboard`, `notification`, `shell`, `process` | pool |

  The gate is `HostConfig::allows_native` (an exact `ns.method` or `ns.*`, from `permissions.native` in `zebra.json`).
- **IPC envelope** (`src/envelope.rs`).
  - Shape: `{version, kind, id, windowId, epoch, method, payload}`.
  - Kinds: hello, event, update, request, response, cancel, dev.
  - Limits: 1 MiB per message, queues of 1024.
- **`zebra.json`** (`src/manifest.rs`, `HOST_SCHEMA = 1`).
  - Contents: application, forms (props, events, controls), menus, trays, timers, permissions, limits.
  - Default limits: 5000 ms budget, 256 MiB heap, 3000 ms request deadline.
- **Dev change table** (`src/changes.rs`).

  | change | reaction |
  |---|---|
  | application, permissions or `package.json` | restart |
  | creation-time property | recreate the window |
  | other property | live setter |
  | forms | `dev.refresh` |
  | CSS | `dev.css` |
  | other frontend file | reload |
  | `backend.js` or limits | new backend epoch |
- **Build-time switch** `LUNARSTORM_APP_RUNTIME`: `lunarstorm` (default), `mock`, or a `.rs` path.
- **Release build:** `cargo build --profile platform --no-default-features --bin lunarstorm-release`. The `platform` profile unwinds on panic and drops devtools.

**Split with `platform/desktop/host`.**
- `platform/desktop/host` (`lunarstorm-host-desktop-backend`) owns the JS side: `Backend<S: Shell>`, one Runtime per epoch, a watchdog on `PULSE`, the `@desktop/bridge` and `@desktop/api` modules (native, `src/desktop_bridge_natives.rs`), and a JSON-only `Shell`.
- `platform/desktop/app` implements `Shell` (`src/runtime/lunarstorm.rs`) and owns windows, natives, the envelope and permissions.
- `_build/lunarstorm-desktop` (from `platform/desktop/host/src/bin/lunarstorm-desktop.rs`) is a minimal tao shell with no WebView that runs one script.

## Browser host (`platform/desktop/web`, `lunarstorm-web <dir> [--port n]`)

- Serves an output dir on loopback, built once with no watcher.
- Injects `src/host.js` (the in-page host: it answers `os.info` and refuses every other native call).
- The backend runs in `src/worker.js`.
- **Hazard:** the bridge exists twice, in `platform/desktop/host/src/desktop_bridge_natives.rs` and `platform/desktop/web/src/worker.js`. Change both.

## Packager (`platform/desktop/pack`, `lunarstorm-pack`)

`lunarstorm-pack <project> --runtime <lunarstorm-release> --out <dir> [--target macos|windows|linux] [--sign id]`
takes a `lunar.project.json` app already built (`build/<name>.jbn`, `build/trust.json`; type `app`) and
attaches the verified package, or an old output dir as a legacy archive. It does not build;
`lunar publish` builds and then runs it.

| target | output | signing |
|---|---|---|
| macOS | `.app`, archive at `Contents/Resources/app.zebra` | `codesign` (ad hoc `-` without `--sign`) |
| Windows | overlay plus `ZEBRATRL` trailer | `signtool` only with `--sign` |
| Linux | directory with `<exe>.zebra` and a `.desktop` file | none |

It does not check that `--runtime` matches `--target`.

## Old forms pipeline (`toolchain/crates/model`, `toolchain/crates/pipeline`)

Not mounted on `lunar`. Its binary is `lunarstorm-build <project> <out>` (`driver.sh pipeline`).

- **`model::extract`** reads `src/app.tsx` and `*.view.tsx` as an AST and executes nothing.
- **`lunarstorm-build`** writes:
  - `backend.js` (a rolldown bundle; `@desktop/*` are external);
  - `frontend/{index.html, main.js, vcl.js, vcl.css, forms/<Form>.js}`;
  - `zebra.json`;
  - a copy of `package.json`.

  It writes nothing on error.
- **Embedded runtimes** (`toolchain/crates/pipeline/assets/`): `vcl.js` mounts the form as DOM controls and remounts it on a dev refresh; `forms.ts` serves the backend's events. (The blank dummies of `e59dce6` are gone.) A forms app (`lunar create desktop`, `"forms": true`) is compiled by the desktop compiler through this pipeline.
- **`lunarstorm-build --types`** always writes `<project>/src/desktop.d.ts`. Don't run it on a tracked template.
- **Example app.** `platform/desktop/examples/app` is hand-written output with a working `vcl.js`. It is the only thing that renders a real UI. Rust tests name its controls, so don't regenerate it.

## Operate

```sh
platform/cli/app/scripts/harness.py                                          # every project and package feature, PASS/FAIL per check
.claude/skills/run-lunarstorm/driver.sh project                              # create cli -> build -> run the .jbn
.claude/skills/run-lunarstorm/driver.sh pipeline platform/desktop/types/app   # old pipeline -> .scratch/run-lunarstorm/dist
.claude/skills/run-lunarstorm/driver.sh web platform/desktop/examples/app wait .vcl-statusbar Ready shot .scratch/run-lunarstorm/web.png
.claude/skills/run-lunarstorm/driver.sh desktop platform/desktop/examples/app
.claude/skills/run-lunarstorm/driver.sh stop
~/.cargo-target/debug/lunar describe                                         # every command as JSON
cargo test -q -p lunarstorm-web
cargo test -q -p lunarstorm --test ui --test cli --test commands --test packages
```

## Hazards

- **Rebuilds always change `backend.js`.** Rolldown embeds the temp work directory path (`$TMPDIR/lunarstorm-backend-<pid>-…`), so the dev table sees a backend change on every rebuild.
- **A failed `lunar bundle` leaves partial output** in `-o`.
- **`platform/extensions/` is not about lunar-extensions.** Its only crate, `project`, is a CLI package.
- **`lunar run`/`debug` on a desktop project need the desktop binaries next to `lunar`** (`lunarstorm-debug`, `lunarstorm-pack` for `publish`). Build them in the same target: `cargo build --bin lunar --bin lunarstorm-debug --bin lunarstorm-release --bin lunarstorm-pack`.
- **The type check needs `tsc`** (`node_modules/.bin/tsc`, else `PATH`); without it `lunar build` prints `type check skipped: tsc is not installed` and still builds.

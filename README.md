# Lunarstorm

Lunarstorm compiles a unified TypeScript form into a WebView frontend and a QuickJS
backend. The JSX returned by `content()` becomes the frontend layout. The class
state and `@action` methods become the backend, and `@outlet` marks the controls
whose properties cross the bridge.

The [unified forms example](platform/development/crates/desktop-compiler/README.md#unified-forms)
connects a button action to a counter label. To inspect the generated `frontend/`,
`backend.js`, and `zebra.json` for that project at `./counter`, run:

```sh
cargo run -p lunarstorm-pipeline --bin lunarstorm-build -- ./counter ./out
```

For a signed desktop app, set `"forms": true` in `lunar.project.json` and run `lunar build`.

Lunarstorm also supports projects with a separately written frontend and backend.
The generated `@lunarstorm/api` client lets the frontend call the host APIs permitted
by `lunar.project.json`.

## Create and ship a desktop app

The desktop workflow currently has a macOS smoke check. Install Xcode command-line
tools, Rust through rustup, Node.js 24+, pnpm as pinned in `package.json`, and Bun for
the JavaScript adapter checks. Cargo uses the pinned `rust-toolchain.toml` toolchain.

From this repository, install the workspace and the developer tools. The installer
copies `lunar`, `lunarstorm-debug`, `lunarstorm-release` and `lunarstorm-pack` to
`~/.local/bin` and `_build/`. `LUNAR_BIN_DIR` changes the installation directory.

```sh
pnpm install --frozen-lockfile
platform/cli/app/install.sh
export PATH="$HOME/.local/bin:$PATH"
lunar project app create ./notes
pnpm exec lunar build ./notes
lunar dev ./notes
```

The notes starter reads and writes `note.txt` under its filesystem permission root.
Edit `notes/lunar.project.json` to choose an existing directory the app can use.
`pnpm exec` makes the repository's TypeScript compiler available to the build.
For projects developed outside this repository, install TypeScript in that project
or put `tsc` on PATH.

After closing the development app, package the signed build and launch it.

```sh
lunarstorm-pack ./notes --runtime _build/lunarstorm-release --out _build/apps
open _build/apps/notes.app
```

Run `lunar build` again after source changes before packaging. The packer consumes
`notes/build/notes.jbn` and `notes/build/trust.json`. The default macOS signature is
ad hoc. Pass `--sign <identity>` to use a code-signing identity.

## Verification

The desktop smoke check creates its own notes project, redirects its filesystem
permission to a temporary directory, builds and packages it through the public
commands, then launches the app and exercises the starter's Save handler.

```sh
python3 platform/desktop/pack/scripts/smoke.py
# Check the installed tools without rebuilding them.
python3 platform/desktop/pack/scripts/smoke.py --bin-dir _build
cargo test --locked -p lunarstorm-model -p lunarstorm-pipeline -p lunarstorm-desktop-compiler -p lunarstorm-development -p lunarstorm-pack
cargo test --locked -p lunarstorm --test commands
bun test toolchain/crates/pipeline/tests/forms-runtime.test.ts
pnpm typecheck
pnpm --filter @coldmind/config --filter @coldmind/bus --filter @coldmind/wire test
```

The root GitHub workflow runs these compiler, CLI, JavaScript and macOS desktop
checks. Broader repository checks are `cargo test --workspace`, `cargo clippy
--workspace --all-targets` and `pnpm test:js`. The frontend integration runner is
`pnpm --dir toolchain/react test:integration` and requires Bun.

## Repository layout

One Cargo workspace and one pnpm workspace live at this root.

| Area | Path | Responsibility |
|---|---|---|
| CLI | [`platform/cli`](platform/cli) | `lunar`, project scaffolding and the command-line runtime host |
| Development | [`platform/development`](platform/development) | Project schema, compilers, type checking, API generation and signing |
| Desktop | [`platform/desktop`](platform/desktop) | Native host, development runner, release runtime and packager |
| Runtime | [`runtime`](runtime) | Event loop, engine contract, QuickJS adapter, bytecode compiler and debugger |
| Extensions | [`extensions`](extensions) | Extension contracts and host API declarations |
| Toolchain | [`toolchain`](toolchain) | Form model/generation and frontend build and development tools |
| UI compiler | [`uisystem/compiler`](uisystem/compiler) | Compiler under construction, starting with the unified TSX source split |
| Shared crates | [`crates`](crates) | CLI contracts, terminal UI and HTTP framing |
| JavaScript | [`framework`](framework) | Shared configuration and reactive libraries |

See [runtime architecture](runtime/docs/architecture.md), [development commands](platform/development/README.md)
and [CLI contracts](doc/cli.md) for the maintained implementation references.

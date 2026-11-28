# lunarstorm-development

`lunar build`, `lunar publish`, `lunar dev`, the project screen, and what `lunar run`/`lunar debug`
do with a project directory, for a `lunar.project.json` project. The project's `type` picks the
host and its compiler.

| command | does |
|---|---|
| `lunar build [dir] [--release <n>] [--key <developer.json>]` | type-checks (`tsc`), compiles, signs: `build/<name>.jbn`, `build/trust.json` |
| `lunar publish [dir] [--release <n>] [--key <developer.json>]` | a release signed with an issued developer key (default `developer.json`); desktop: also packed by `lunarstorm-pack` into `build/publish/` |
| `lunar dev [dir]` | = `lunar debug [dir]` |
| `lunar run <dir>` | CLI: the entry on this binary; desktop: builds the signed `.jbn` and opens it with `lunarstorm-debug --release <jbn> <trust.json>` |
| `lunar debug <dir>` | CLI: the entry under the DAP debugger; desktop: `lunarstorm-debug <dir>` (rebuilds and reloads on change) |
| `lunar` (inside a project) | the project screen: build state, keys, git, dependencies, and the actions spelled out for this project |

Without `dir`, the project is found by searching up for `lunar.project.json`, as `tsc` does.

## Dependencies

- The dependencies are the `dependencies`, `devDependencies` and `optionalDependencies` of
  `lunar.project.json`; `lunar add`/`install`/`ci` (`toolchain/jetpack`) install them into
  `node_modules` and pin them in `lunar-lock.json`.
- `run`, `debug`, `build` and `publish` stop before doing anything when a declared package is not
  installed (`node_modules/<name>` in the project or an ancestor directory):
  `not installed: a, b; run `lunar install``. Decision: a clear stop beats a module-resolution
  error from deep inside the program.
- The project screen shows `N declared · installed|M missing (names) · lunar-lock.json|rustnpm-lock.json|no lockfile`,
  and lists `lunar install` first among the actions while a package is missing.

## Type checking

`lunar build` runs `tsc --noEmit` before compiling:
- with the project's own `tsconfig.json`, when there is one;
- otherwise with a generated `.lunar/tsconfig.json` built from `compilerOptions` in
  `lunar.project.json` (`types` defaults to `[]`; `include` `["../**/*", "types/**/*"]`;
  `exclude` `["../node_modules", "../build"]`).

The runtime's declarations (`index.d.ts`, `globals.d.ts`, the host's `.d.ts`) are written to
`.lunar/types` on every build by the host's `Target::prepare`. `tsc` is `node_modules/.bin/tsc`,
else the one on `PATH`; with no `tsc`, the check is skipped with
`tsc is not installed (npm i -D typescript)`; with neither a `tsconfig.json` nor `compilerOptions`,
with `no tsconfig.json`. A dev build (`lunar debug`) is not type-checked. Package calls are checked against the packages' own declarations.

## Crates

| crate (`crates/`) | role |
|---|---|
| `lunarstorm-project-file` | the project file: schema, load, validation, migration |
| `lunarstorm-compiler` | shared: `Target`, `assemble`, `build`, `check_project`, `write_types`, signing, developer keys |
| `lunarstorm-cli-compiler` | the CLI host's `Target` (`program`, `module`) |
| `lunarstorm-desktop-compiler` | the desktop host's `Target` (`app`) and its dev build |
| `lunarstorm-hostapi-client` | the frontend's generated `@lunarstorm/api` |

## Public surface

- `command::package()`: the `build` package (`build`, `publish`, `dev`) with the project screen as its context section.
- `command::projects() -> (Runner, Runner)`: the `run` and `debug` runners for a project directory, handed to the runtime package by `platform/cli/app/src/main.rs`.
- `command::Runner`: `fn(&Path, &[String]) -> Result<i32, Failure>`.
- `overview::sections()`: the project screen.
- `target(kind) -> &dyn Target`.

## Build and test

```bash
cargo test -p lunarstorm-development
cargo test -p lunarstorm --test packages --test commands   # the commands on the real binary
platform/cli/app/scripts/harness.py                        # every feature, real registry, tsc, windows
```

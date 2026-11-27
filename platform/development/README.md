# lunarstorm-development

`lunar build` and `lunar dev` for a `lunar.project.json` project; the project's `type` picks the
host and its compiler.

| command | does |
|---|---|
| `lunar build [dir] [--release <n>] [--key <developer.json>]` | type-checks (`tsc`), compiles, signs: `build/<name>.jbn`, `build/trust.json` |
| `lunar dev [dir]` | `app`: `lunarstorm-debug <dir>` (rebuilds and reloads on change); `program`/`module`: `lunar run <entry>` |

## Crates

| crate (`crates/`) | role |
|---|---|
| `lunarstorm-project-file` | the project file: schema, load, validation, migration |
| `lunarstorm-compiler` | shared: `Target`, `assemble`, `build`, type check, signing, developer keys |
| `lunarstorm-cli-compiler` | the CLI host's `Target` (`program`, `module`) |
| `lunarstorm-desktop-compiler` | the desktop host's `Target` (`app`) and its dev build |
| `lunarstorm-hostapi-client` | the frontend's generated `@lunarstorm/api` |

## Public surface

- `command::package()`: the `development` package (`build`, `dev`).
- `target(kind) -> &dyn Target`.

## Build and test

```bash
cargo test -p lunarstorm-development
```

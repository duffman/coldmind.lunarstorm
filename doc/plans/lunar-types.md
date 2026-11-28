# Plan: `lunartypes`, the runtime's types from the builtins and the extensions

Status: **design, not built.** Base: `runtime/typescript-declarations` (crate
`lunarstorm-typescript-declarations`, npm package `lunartypes`), which exists and is described in its
README. This plan grows that package; it does not start another one.

## Today

| part | where | what it does |
|---|---|---|
| declarations | `runtime/engine-contract/src/native_declarations.rs` (`ModuleDecl`, `Item`, `Ty`) | every native a script can reach, declared once in Rust; the same declaration checks arguments at run time |
| builtins | `lunarstorm_event_loop_runtime::builtin_declarations()` | the `node:*` modules and the globals (items on `globalThis`) |
| host modules | each host's Runtime (`lunarstorm-host-command-line`, `lunarstorm-host-desktop-backend`) | what one host adds |
| extensions | HostApi (`extensions/hostapi`), installed by a host's manifest | `lunarstorm:hostapi`, `lunarstorm:hostapi/<area>` |
| emitter | `emit(&Surface)` in `runtime/typescript-declarations/src` | layers by subtraction into `index.d.ts`, `globals.d.ts`, `cli.d.ts`, `desktop.d.ts`, `extensions/hostapi.d.ts` |
| collection | `type_files()` in `platform/cli/host/src/lunar_runtime_commands.rs` | builds each host's Runtime (never started) and splits the layers |
| delivery | `lunar types` → `dist/` (committed); `lunar build` → `<project>/.lunar/types` | projects are type-checked against the files of the binary that runs them |

## Target

### 1. One package, one entry point per layer

| import | file | holds |
|---|---|---|
| `lunartypes` | `index.d.ts` | what every host offers: the `node:*` modules |
| `lunartypes/globals` | `globals.d.ts` | `console`, timers, `Buffer`, `process`, … |
| `lunartypes/cli`, `lunartypes/desktop` | `<host>.d.ts` | one host's modules; references `index` and the extensions it installs |
| `lunartypes/extensions/<name>` | `extensions/<name>.d.ts` | one extension, as a host installs it |

- `package.json` `exports` gets `./globals` and `./extensions/*` (today: `.`, `./cli`, `./desktop`).
- A project names its host once: `compilerOptions.types: ["lunartypes/cli"]`, as with `@types/node`.
- Decision: one package with entry points, not one package per host. The layers are cut from one
  Runtime build, so they must version together.

### 2. The binary carries the types that match it

- `lunar` embeds `type_files()` already. `lunar new`, `lunar create` and `lunar build` write them as
  `node_modules/lunartypes` (a real package, not only `.lunar/types`), so editors resolve
  `lunartypes/cli` with no extra configuration.
- The files always match the runtime that runs the code: no registry round trip, no version drift.
- Publishing `lunartypes` to the npm registry is for editors and CI without `lunar`; the version is
  the runtime's version (`CARGO_PKG_VERSION` of `lunarstorm`).

### 3. Extensions bring their own declarations

- An extension declares its modules with the same `ModuleDecl` it registers (HostApi already does).
- `emit` writes one `extensions/<name>.d.ts` per extension a host installs, with the JSDoc from each
  item's `about`, and the host file references it.
- A third-party extension: `lunar types --extension <dir>` emits only that extension's file, for it to
  ship as `lunartypes-<name>` or inside its own package's `types`.

### 4. Types narrowed to the project's permissions

- `lunar build` writes `.lunar/types/project.d.ts`: only the HostApi areas in `permissions.hostapi`
  and the extensions the project uses are declared.
- A call the app may not make then fails in `tsc` (TS2339/TS2307), not at run time.
- Same source as the frontend's `@lunarstorm/api` (`lunarstorm-hostapi-client`), so the backend and
  the frontend agree on the permitted surface.

### 5. Checks that keep the types honest

| check | where | fails when |
|---|---|---|
| current | `tests/generated.rs` (exists) | `dist/` differs from what the emitter writes |
| accepted | `check/*.ts` through `tsc` (exists for the core) | a call that must type-check does not; one file per entry point |
| rejected | `check/negative.ts` with `@ts-expect-error` (exists) | a call that must fail type-checks |
| coverage | new test over `builtin_declarations()` and each host's natives | a registered native has no declaration, or a declaration has no native |
| API diff | `lunar types --diff <old dir>` | prints removed and changed items; release CI fails on removals without a major version |

### 6. Metadata in the JSDoc

- `@since <runtime version>` per item, from a `since` field on `Item` (absent = the first version).
- `@host cli|desktop` on items a single host provides.
- `@deprecated <reason>` from a `deprecated` field on `Item`.

## Order

1. Entry points `globals` and `extensions/*` in `package.json`; `check/` per entry point.
2. `node_modules/lunartypes` written by `lunar new`/`create`/`build`; templates set
   `types: ["lunartypes/<host>"]`.
3. The coverage test.
4. Per-extension emit and `lunar types --extension`.
5. `project.d.ts` from the permissions.
6. `@since`/`@deprecated`, then `--diff`.

Each step ends with `cargo test -p lunarstorm-typescript-declarations`, the `lunarstorm` suites
for the commands it touches, and `platform/cli/app/scripts/harness.py`.

## Open decisions (the user's)

- Publish `lunartypes` to the public registry, or ship it only inside `lunar`.
- `node_modules/lunartypes` vs `.lunar/types` with `paths`: the first works in every editor; the
  second keeps generated files out of `node_modules`.

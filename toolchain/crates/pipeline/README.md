# lunarstorm-pipeline

The forms compiler splits a unified `.tsx` form into a frontend and a backend.
`content()` supplies the generated WebView layout. `@action` methods and class
state become backend JavaScript. `@outlet` declarations specify which controls
the backend can read and update. The host configuration connects the two sides.

`lunarstorm-build <project> <out>` writes `frontend/`, `backend.js`, and
`zebra.json`. The desktop compiler uses the same compiler outputs when building
a signed `.jbn` app.

## Public surface

- `compile(project_root) -> Result<CompiledProject, Failure>` returns the generated
  frontend, backend, host configuration, and validated model.
- `build(project_root, out) -> Result<Project, Failure>`; `Failure` is `Model(Vec<Diagnostic>)`,
  `Backend(String)` (rolldown diagnostics) or `Io`. Writes `zebra.json` (host config, 4e/4d),
  `backend.js` (4c), `frontend/**` (4b) and a copy of `package.json`.
- `host::host_config` (`HOST_SCHEMA = 1`, `APPLICATION_OWNER`, `CONTEXT_POPUP`),
  `backend::generate` (`RUNTIME_MODULE = "@desktop/forms"`, `HOST_MODULES`),
  `frontend::generate`, `types` (writes `src/desktop.d.ts`).
- `command`: the `build` package for `lunarstorm-cli-contract`: `lunarstorm build [-p <dir>]
  [-o <dir>]` (output defaults to `<project>/dist`), `build types`, `build check`;
  `command::report` and `write_types` are shared with the binary.
- Binary `lunarstorm-build <project> <out>` and `lunarstorm-build --types <project>`.
  Exit 0 built, 1 compile errors or write failure, 2 usage.

## How it fits

Depends on `lunarstorm-model` and `lunarstorm-cli-contract` (`crates/cli-contract`);
bundles with `rolldown =1.3.1` on a tokio runtime. The directory output is what
`platform/desktop/app`'s `OutputDirPipeline` loads. The form backend, DOM renderer
and stylesheet are embedded from `assets/`. Spec: section 4.

## Build, test, run

```bash
cargo run -p lunarstorm-pipeline --bin lunarstorm-build -- toolchain/crates/model/tests/fixtures/split-starter _build/out
cargo test -p lunarstorm-pipeline
bun test toolchain/crates/pipeline/tests/forms-runtime.test.ts
```

Tests in `tests/`: `host.rs`, `backend.rs` (runs the bundled backend in a script harness),
`frontend.rs` (loads the built starter and checks its element tree), `types.rs` (type-checks
the starter with the real `tsc`, so it needs `tsc` on the PATH).

## Decisions and hazards

- Never a partial build: backend bundling, the only step that can fail on project code,
  runs before the first write, so a failing build leaves the previous output intact. The
  `frontend/` directory is removed and rewritten whole so a deleted form's module is not
  served stale.
- Fix (`backend.rs`): bundling work directories were named by pid and clock; two threads
  could get the same one and bundle each other's entry. Now a process-wide sequence number
  plus `create_dir` (which fails on an existing name). Test:
  `concurrent_builds_each_bundle_their_own_project`.
- Fix (`backend.rs`): a relative project root produced relative class paths in the entry
  and "Module not found"; the root is canonicalized in `generate`. Test:
  `the_cli_builds_a_project_given_by_a_relative_path`.
- Work directories live under `std::env::temp_dir()` and are removed on drop.
- Split forms expose every named control. In unified forms, outlet properties
  and their change events cross the bridge, as do events wired to actions.
- Form modules are plain JS calling `h(C.X, props, ...children)` with no per-project
  bundling, so a view edit regenerates one file and maps to `dev.refresh` of that form.
- `--project` is an option, not a positional, to avoid clashing with the subcommand names.

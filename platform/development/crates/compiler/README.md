# lunarstorm-compiler

The shared part of every host's compiler: a `lunar.project.json` project in, a signed
`build/<name>.jbn` and `build/trust.json` out. Each host adds only a `Target`
(`crates/cli-compiler`, later `crates/desktop-compiler`).

```text
load (lunarstorm-project-file) → check_target → check_types (tsc --noEmit)
  → Target::compile_backend + Target::resources → sign → write
```

## Public surface

- `trait Target`: `name`, `kinds`, `areas`, `compile_backend(entry, name, version, release) -> Builder`,
  `resources(root, project)` (none by default).
- `build(root, &dyn Target, &Key, release) -> Result<Built, Error>`; `Key::{Development, Developer(path)}`.
- `check_target`, `check_types`, `spec_areas(spec)`, `write(root, name, builder, signer, metadata)`,
  `development_key(root)`.
- `developer`: developer keys issued by Lunarstorm (`ROOT`, `DeveloperKey`, `issue`, `signed_by`),
  moved here from `lunarstorm-project`, which re-exports it.

## Decisions

- A backend is compiled by a Runtime of the host that runs it, so host modules resolve as
  natives and stay out of the package.
- The Runtime only strips types; `tsc --noEmit` (the project's `node_modules/.bin/tsc`,
  else `tsc` on `PATH`) is the type check (`check_project`): on the project's `tsconfig.json`,
  else on `.lunar/tsconfig.json` generated from the `compilerOptions` in `lunar.project.json`
  (`types` defaults to `[]`; the sources plus `.lunar/types`, the host's declarations that
  `Target::prepare` writes through `write_types`). Neither, or no `tsc`: skipped, and
  `Built::skipped_check` says why. The caller prints it; a skip is never silent.
- `permissions.hostapi` must name areas of the target host's spec.
- Nothing is written before the backend compiled: a failed build keeps the previous package.
- The development key is `.lunar/dev.der`, created owner-only (0600) on first use.

## Users

`lunarstorm-project` (`lunar project compile`/`sign` on a project with `lunar.project.json`).

## Build and test

```bash
cargo test -p lunarstorm-compiler -p lunarstorm-cli-compiler
```

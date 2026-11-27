# lunarstorm-desktop-compiler

`Desktop`: the `lunarstorm-compiler` `Target` for `app` projects, and `dev(root)`, the
in-memory build `lunar dev` (`lunarstorm-debug`) reloads from. One signed `.jbn` holds the app:

| package part       | from                                                           |
|--------------------|----------------------------------------------------------------|
| modules (bytecode) | `backend.entry`, compiled by `lunarstorm_host_desktop_backend::compile` |
| `frontend/**`      | `frontend.root`, bundled by `devtools_bundler` (`build/frontend`, dev: `.lunar/frontend`) |
| `host.json`        | `host_config(project)`: the desktop host configuration (`HostConfig::parse`) |

## Public surface

- `Desktop` (`Target`): `prepare` writes `node_modules/@lunarstorm/api` for
  `permissions.hostapi`; `compile_backend`; `resources(root, project, mode)`.
- `dev(root) -> Result<(package, trust json), Error>`: signed with a key made per process.
- `host_config(&Project) -> Value`; `HOST_CONFIG` (`host.json`), `FRONTEND` (`frontend/`).

## Decisions

- `@lunarstorm/api` goes into `node_modules` directly, so `tsc`, the editor and the bundler
  resolve it without `npm install`; rewritten only when it changes.
- The bundler builds `index.html`; `frontend.entry` must be it, and every window `page` must be
  in the bundle's output (other pages go in `<frontend.root>/public`).
- Each window is a form without controls, with its `page`; `application.id` is the project name.
- No bundler config discovery (`build_with_config(.., None)`).
- Depends on the desktop host library, not `lunarstorm-platform`, which depends on this crate
  (`ProjectPipeline`, `assets::{HOST_CONFIG, FRONTEND}`).

## Build and test

```bash
cargo test -p lunarstorm-development          # lunar build on program and app projects
cargo test -p lunarstorm-platform --test e2e_project   # lunarstorm-debug on a project
```

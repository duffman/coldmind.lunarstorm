# lunarstorm-project-file

`lunar.project.json`: the one description of a Lunarstorm project. Every host's compiler
(`platform/development/crates/*-compiler`), `lunar project` and the hosts read it through
this crate; it depends on no host.

## Public surface

- `load(dir) -> Result<Project, Problems>`: reads `<dir>/lunar.project.json` and checks it.
  Every problem names the file and the field (`windows[1].page: '…' does not exist`).
- `validate(root, file, &Project) -> Vec<Problem>`: the rules the schema cannot express.
- `migrate(dir) -> Result<Project, Problems>`: builds the file of an old `package.json`
  project (`name`, `version`, `main`, `lunar.type`); `program` and `module` only.
- `save(dir, &Project)`: writes the file; never replaces one.
- Types: `Project`, `Kind` (`program`, `module`, `app`), `Backend`, `Frontend`, `Window`,
  `Permissions`, `Limits`; `FILE`, `SCHEMA` (1).

```json
{
  "schema": 1, "name": "hello", "version": "0.1.0", "type": "app",
  "backend":  { "entry": "src/backend/main.ts" },
  "frontend": { "root": "frontend", "entry": "index.html" },
  "windows":  [{ "name": "Main", "caption": "Hello", "width": 800, "height": 600, "page": "index.html" }],
  "permissions": { "fs": ["~/Documents/hello"], "hostapi": ["fs"] },
  "limits": { "budgetMs": 5000 }
}
```

| rule | applies to |
|---|---|
| `backend.entry` exists, relative, inside the project | all; required for `program`, `module` |
| `frontend` (an existing directory), at least one window | `app` |
| window names unique and non-empty; `page` and `frontend.entry` exist under `frontend.root` | `app` |
| no `frontend`, `windows`, `menus`, `trays`, `timers` | `program`, `module` |
| unknown fields refused | all |

## Decisions

- `package.json` keeps only npm dependencies; `lunar.type` there is read once, by `migrate`.
- An old `app` (VCL-style TSX forms) is not migrated: the new frontend has no forms, so it is
  recreated from the `app` template.
- `permissions`, `limits`, `menus`, `trays`, `timers` keep their desktop host configuration
  meaning; `menus`, `trays` and `timers` pass through as JSON and the desktop compiler checks
  them with the desktop host's parser.
- `permissions.hostapi` is checked by the target's compiler against its host's spec, not here.

## Build and test

```bash
cargo test -p lunarstorm-project-file
```

# lunarstorm-desktop-types (platform/desktop/types)

The desktop product's project types: `app`, a desktop app `lunar dev` runs and `lunar build`
builds (`lunar.project.json`, `src/backend/main.ts`, `frontend/index.html`,
`frontend/src/main.ts`, `tsconfig.json`), with the action `create`
(`lunar project app create notes`). It targets lunar only. `{{name}}` in its files becomes the
project's name.

Each top-level folder except `src` holds one type's files; `build.rs` (the same script as
`lunarstorm-cli-types`) embeds them as `FILES`, and `types()` registers them with
`lunarstorm-project`.

```text
cargo build -p lunarstorm-desktop-types
```

# {{name}}

A Lunarstorm desktop app.

| path | what |
|---|---|
| `lunar.project.json` | the app: windows, permissions, limits |
| `src/backend/main.ts` | the backend, compiled to bytecode for the desktop host |
| `frontend/` | the page each window shows (`index.html`), bundled into the app |
| `node_modules/@lunarstorm/api`, `.lunar/types/` | generated on every build: the host's API and types |

```text
lunar dev        run it, rebuilding and reloading on change
lunar build      type-check and build build/{{name}}.jbn
```

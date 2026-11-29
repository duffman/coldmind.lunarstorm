# lunarstorm-hostapi-client

Generates `@lunarstorm/api`, the npm package a desktop frontend calls its host through:

```ts
import { api } from '@lunarstorm/api';
const text = await api.fs.readText('notes.txt');   // Promise<string>, typed from the host
```

## Public surface

- `generate(modules, permitted, version) -> Result<GeneratedPackage, String>`: from the host
  Runtime's module declarations (`lunarstorm_host_desktop_backend::declarations()`), one
  member per permitted area (`lunarstorm:hostapi/<area>`). Files: `package.json`, `index.js`,
  `index.d.ts`.
- `write_if_changed(dir, &package)`: writes into `<project>/.lunar/api/`, skipping files
  whose content is unchanged; returns what it wrote.
- `NAME` (`@lunarstorm/api`).

## Decisions

- Signatures come from the same declarations `lunar types` renders
  (`lunarstorm_typescript_declarations::exports`), so frontend and backend types agree.
- Names are the host's; a different name is chosen in the area (`Area::NAME`, its functions),
  never remapped here.
- Only permitted areas exist in `api`; an area the host does not declare is an error.
- Transport: `window.lunarstorm.call(method, args)`, injected by the WebView shell
  (`platform/desktop/app/src/shell/shell.js`), the same IPC client as `window.lunarstorm.hostapi`.
  Without it a call rejects with `code: 'ENOHOST'`.

## Build and test

```bash
cargo test -p lunarstorm-hostapi-client   # needs tsc and node on PATH
```

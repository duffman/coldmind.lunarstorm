# lunarstorm-desktop-compiler

`Desktop`: the `lunarstorm-compiler` `Target` for `app` projects, and `dev(root)`, the
in-memory build `lunar dev` (`lunarstorm-debug`) reloads from. One signed `.jbn` holds the app:

| package part       | from                                                           |
|--------------------|----------------------------------------------------------------|
| modules (bytecode) | `backend.entry` or the generated forms backend, compiled by the desktop host |
| `frontend/**`      | A bundle of `frontend.root` or the generated form pages |
| `host.json`        | The project windows or form definitions, plus project permissions and limits |

## Public surface

- `Desktop` (`Target`): `prepare` writes `node_modules/@lunarstorm/api` for
  `permissions.hostapi`; `compile_backend`; `resources(root, project, mode)`.
- `dev(root) -> Result<(package, trust json), Error>`: signed with a key made per process.
- `host_config(&Project) -> Value`; `HOST_CONFIG` (`host.json`), `FRONTEND` (`frontend/`).

## Unified forms

Set `"forms": true` on an app project. The compiler takes the entry, pages, and
windows from `src/app.tsx` and the forms under `src/`. Existing split forms can be
used alongside unified forms in the same project. Set permissions and limits in
`lunar.project.json` and include `.lunar/types/forms.d.ts` in your `tsconfig.json`
with `"jsx": "preserve"`.

`lunar.project.json`

```json
{"schema": 1, "name": "counter", "type": "app", "forms": true}
```

`src/app.tsx`

```tsx
export default (<application id="dev.lunarstorm.counter" name="Counter" mainForm="Main" />);
```

`src/forms/main.tsx`

```tsx
import { action, Form, outlet, type Label } from '@desktop/forms';

export class Main extends Form {
  @outlet count!: Label;
  #clicks = 0;

  @action increment(): void {
    this.count.caption = String(++this.#clicks);
  }

  content() {
    return (
      <form name="Main" caption="Counter">
        <label name="count" caption="0" />
        <button name="increment" caption="Increment" onClick={this.increment} />
      </form>
    );
  }
}
```

Run `lunar dev` or build a signed `.jbn` with `lunar build`. The generated
WebView renders the layout, sends the click through the desktop bridge, and
applies the outlet update from the backend.

## Decisions

- `@lunarstorm/api` goes into `node_modules` directly, so `tsc`, the editor and the bundler
  resolve it without `npm install`; rewritten only when it changes.
- The bundler builds `index.html`; `frontend.entry` must be it, and every window `page` must be
  in the bundle's output (other pages go in `<frontend.root>/public`).
- In a web frontend project, each window is a form with its `page`, and `application.id` is the project name.
- No bundler config discovery (`build_with_config(.., None)`).
- Depends on the desktop host library, not `lunarstorm-platform`, which depends on this crate
  (`ProjectPipeline`, `assets::{HOST_CONFIG, FRONTEND}`).

## Build and test

```bash
cargo test -p lunarstorm-development          # lunar build on program and app projects
cargo test -p lunarstorm-desktop-compiler --test forms # signed dev/release packages and action dispatch
cargo test -p lunarstorm-platform --test e2e_project   # lunarstorm-debug on a project
```

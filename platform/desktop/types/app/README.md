# {{name}}

A LunarStorm desktop app: `src/app.tsx` declares the application, and each form is one
module (`src/forms/*.tsx`). In a form class, `content()` is the layout (the frontend),
`@outlet` members are the controls the backend reads and writes, and `@action` methods
are what the UI may call; they run on the backend. Everything else stays on the backend.

| file | what |
|---|---|
| `src/forms/main.tsx` | the main window: Greet, File › Open… into the memo, Help › About, its size kept in `~/Documents/<app>.settings.json` |
| `src/forms/about.tsx` | the About window |

```text
lunar debug      run it, rebuilding and reloading on change
lunar run        run it as it ships
lunar build      type-check and build build/{{name}}.jbn
lunar publish    sign with your developer key and pack it
```

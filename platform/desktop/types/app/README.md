# {{name}}

A Lunarstorm desktop app: `src/app.tsx` declares the application, and each form is one
module (`src/forms/*.tsx`). In a form class, `content()` is the layout (the frontend),
`@outlet` members are the controls the backend reads and writes, and `@action` methods
are what the UI may call; they run on the backend. Everything else stays on the backend.

```text
lunar build -p . -o dist                 build into dist/
lunarstorm-debug dist                    run it, rebuilding on change
```

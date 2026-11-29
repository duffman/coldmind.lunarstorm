# UI compiler

The first compiler step reads one unified TSX form. Its `content()` method
returns one JSX element. `split` returns the JSX as `frontend_jsx` and the module
with that method blanked out as `backend_source`.

The source split uses the workspace's TSX parser. It preserves the backend
line breaks and leaves markers such as `@action` in the backend input for a
later compiler step.

```sh
cargo test -p lunarstorm-ui-compiler
```

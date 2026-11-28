# lunarstorm-cli-compiler

`Cli`: the `lunarstorm-compiler` `Target` for the CLI host. It builds `program` and `module`
projects (`lunar create cli|module`, `lunar new`); its areas are those of
`lunarstorm_host_command_line::spec()` (`ui`).

- **Backend.** Compiled by `lunarstorm_host_command_line::compile`, the path `lunar jbn build`
  uses, so the package links against exactly the modules `lunar run` provides. No resources.
- **`prepare`.** Writes `lunarstorm_host_command_line::type_files()` (the files `lunar types`
  writes: `index.d.ts` with the `node:*` modules, `globals.d.ts`, `cli.d.ts`, `desktop.d.ts`,
  `extensions/hostapi.d.ts`) to `.lunar/types` through
  `lunarstorm_compiler::write_types`, so the type check sees the runtime the program runs on.

```bash
lunar build <dir>                  # a dir with lunar.project.json
lunar run --trust <dir>/build/trust.json <dir>/build/<name>.jbn
cargo test -p lunarstorm-cli-compiler
```

# lunarstorm-cli-compiler

`Cli`: the `lunarstorm-compiler` `Target` for the CLI host. It builds `program` and `module`
projects; its areas are those of `lunarstorm_host_command_line::spec()` (`ui`).

The backend is compiled by `lunarstorm_host_command_line::compile`, the path `lunar jbn build`
uses, so the package links against exactly the modules `lunar run` provides. No resources.

```bash
lunar project compile <dir>        # a dir with lunar.project.json
lunar run --trust <dir>/build/trust.json <dir>/build/<name>.jbn
cargo test -p lunarstorm-cli-compiler
```

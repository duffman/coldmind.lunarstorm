# lunarstorm-pack

Packages the signed app produced by `lunar build` with a prebuilt
`lunarstorm-release` executable and signs the result for the target OS. The
package signature and its trust file travel together in the app attachment.
A developer tool; the shipped desktop process never links it.

## Public surface

One binary, `lunarstorm-pack`:

```
lunarstorm-pack <project> --runtime <lunarstorm-release> --out <dir>
                [--target macos|windows|linux] [--sign <identity>]
```

Prints the path of the produced artifact. `--target` defaults to the host OS
(`Target::host()`). Module `package` (private to the binary): `Target`, `exe_name`
(lowercase, hyphen-separated ASCII, `app` if nothing is left) and `package`.

For a directory containing `lunar.project.json`, run `lunar build <project>`
first. The packer reads `build/<name>.jbn` and `build/trust.json`, verifies the
package, and preserves those bytes in the attachment. A project name containing
`/` uses `-` in the package filename, matching the compiler. The project must
have type `app`.

Generated directories containing `zebra.json`, `backend.js`, and `frontend/`
are also accepted and packaged as a legacy archive.

| target  | output                                                        | signing                          |
|---------|---------------------------------------------------------------|----------------------------------|
| macOS   | `<Name>.app`, archive at `Contents/Resources/app.zebra`, Info.plist, icns from PNG | `codesign --force --deep --options runtime --sign <id or ->` |
| Windows | `<name>.exe` with the archive appended as an overlay          | `signtool sign /fd SHA256 /n <id>`, only if `--sign` |
| Linux   | `<name>/<name>`, `<name>.zebra`, `<name>.desktop`             | none                             |

## How it fits

Depends on `lunarstorm-platform` (`platform/desktop/app`, `default-features = false`) for
the shared attachment readers and writers, `OutputDirPipeline`, `append_overlay`
and `HostConfig`. The packer verifies signed input with the release runtime's
reader before publishing the OS package. Spec: section 6.3 (Release).
The area overview is `platform/README.md`.

## Build, test, run

```bash
cargo build --profile platform --no-default-features --bin lunarstorm-release --bin lunarstorm-pack
lunar project app create notes
lunar build notes
lunarstorm-pack notes --runtime <path-to-lunarstorm-release> --out _build/pack
cargo test -p lunarstorm-pack
```

Unit tests cover legacy and signed Windows/Linux attachments, signature refusal,
missing builds, project kinds, executable names, plist contents and icons. The
desktop smoke test exercises the public command sequence and macOS launch.

## Decisions and hazards

- A missing package or trust file reports the path and asks for `lunar build`.
  Packaging uses the existing build, so rebuild after changing the source.
- On macOS the signature is never skipped: without `--sign` the bundle is ad-hoc signed
  (`-`), because Apple silicon will not run an unsigned binary.
- On Windows the overlay is appended before `signtool` runs, because signtool puts the
  certificate table after it; signing first would break the trailer lookup.
- Build the runtime with the `platform` profile, not `release` (abort-on-panic).
- The `--runtime` binary is attached by copy. Its header must match `--target` (Mach-O for
  macOS, PE `MZ` for Windows, ELF for Linux; `executable_target`), or nothing is written.
  It is not checked to be a release runtime.

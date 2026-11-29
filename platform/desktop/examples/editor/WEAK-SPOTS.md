# Weak spots found by building the editor

The editor (`src/forms/main.tsx`) was built as a user would build it: `lunar create desktop`,
the default forms template, `lunar build` (type-checked), `lunar debug`. `scripts/drive.py`
runs it with hidden windows and drives it over the automation socket; its last run gave
12 passed, 4 failed. Each failure below is from that run; the rest were found while writing
the app, by reading the code, and are marked so.

## Seen failing when the app is run (`scripts/drive.py`)

| # | weak spot | what the driver saw | where |
|---|---|---|---|
| 1 | **Quit loses unsaved changes.** File › Quit (⌘Q) exits without asking `onCloseQuery`. | `FAIL File › Quit with unsaved changes asks first: the app exited at once, no question` | `quit()` sends `onQuit` as an event and sets `exit`: `platform/desktop/app/src/ui.rs:947` |
| 2 | **Quit never sends `onClose`**, so per-window cleanup (the editor keeps its window size there) never runs. | `FAIL Quit runs formClose (window size kept)`: settings have no `width` | same `quit()`; `onClose` is only sent by `finish_close`, `mod.rs:933` |
| 3 | **An async `onClose` is cut off.** Closing a clean main window sends `onClose`, then quits at once; the handler's `await`s never finish. | `FAIL closing a clean window finishes formClose (window size kept)`: settings have no `width` | `finish_close` → `quit()` with no wait for the backend, `mod.rs:933-950` |
| 4 | **A native dialog freezes the app.** `dialog.message/openFile/saveFile` run on the UI thread and block it: no IPC, no timers, no automation answers while a dialog is up. The dialog also shows on screen under `LUNAR_HIDDEN_WINDOWS=1`. | `FAIL the app keeps answering while the unsaved-changes question is up: no answer in 3 s (timed out)` | `rfd` blocking calls in `dialog_call`, `platform/desktop/app/src/ui/services.rs:205` |

## Found while writing the app (read in the code; not yet shown by a run)

| # | weak spot | effect on the editor | where |
|---|---|---|---|
| 5 | **The close question has a 3 s deadline.** A backend that waits on the user longer than `limits.requestDeadlineMs` (3000) has its `onCloseQuery` cancelled and the window closes. Hidden today by #4 (the frozen loop never checks the deadline); once #4 is fixed, a slow answer to "Save changes?" closes the window and loses the edits. | the unsaved-changes guard | `default_deadline`, `platform/desktop/app/src/manifest.rs:321`; expiry in `mod.rs` (`passed its deadline`) |
| 6 | **No Cancel in message dialogs.** `buttons` is `ok`, `okCancel` or `yesNo`; there is no Save / Don't Save / Cancel. | "Save changes?" can only save or discard; leaving the window open needs a cancelled save dialog | `services.rs:248` |
| 7 | **A memo has no selection or caret.** Props are `text`, `placeholder`, `readOnly`, `password`, `wordWrap`. | Find cannot select the match or step to the next one (it counts and names the first line); no line:column in the status bar; Replace only works as Replace All | `MEMO`, `toolchain/crates/model/src/schema.rs:105` |
| 8 | **No way to focus a control.** | Edit › Find… shows the find bar but the cursor stays in the document | no `focus` for controls in `services.rs` (`window.focus` only) |
| 9 | **Menus are fixed at build time.** `menu.*` has `setEnabled`, `setChecked`, `setCaption`; no add/remove and no `setVisible`, although `visible` is a menuitem prop. | Open Recent is five fixed items, unused ones read "—" and are disabled | `menu_call`, `services.rs:145` |
| 10 | **The form typings promise props the runtime does not have.** A control's property is wired only when the layout sets it; the `.d.ts` declares every prop. `this.doc.wordWrap = true` with no `wordWrap` in the layout type-checks and silently does nothing. | the editor sets every prop it writes in `content()` | `Control` constructor, `toolchain/crates/pipeline/assets/forms.ts:35`; `.lunar/types/forms.d.ts` |
| 11 | **`native` is `any`.** `dialog`, `window`, `menu`, `app` calls are not type-checked; a misspelt method fails only when called. | every native call in the editor is unchecked | `.lunar/types/desktop.d.ts` (`export const native: any`) |
| 12 | **The file dialogs and `fs` disagree.** `openFile`/`saveFile` return any path; `readText`/`writeText` refuse paths outside the project's `fs` roots (`EACCES`), and picking a file grants nothing. | a file outside `~/Documents` opens a dialog, then fails with "Not opened: EACCES" | `fs` roots in `lunar.project.json`; dialog in `services.rs:205` |
| 13 | **Automation cannot answer a native dialog.** | Open…, Save As… and the close question cannot be driven; the driver opens files through Open Recent and saves only an already-named file | `platform/desktop/app/src/automation.rs` (no dialog op) |
| 14 | **No clipboard service.** The Edit roles (cut/copy/paste) work on the focused page; the backend cannot read or write the clipboard. | no "Copy file path", no paste-as-new | no `clipboard` namespace in `services.rs` |

## Fixed on this branch

| # | weak spot | fix |
|---|---|---|
| 15 | **A forms app's icon never reached the build.** `<application icon="assets/icon.png">` was accepted, but the file was not carried: no window icon, no `icon.icns` in the packed app, no error. | `forms_app` carries the icon file and fails the build when it is missing (`platform/development/crates/desktop-compiler/src/lunar_desktop_compiler.rs`, test `a_forms_app_carries_its_application_icon`) |

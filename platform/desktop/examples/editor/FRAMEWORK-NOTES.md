# Framework candidates found while building the editor

Code the editor had to write itself that every document-style desktop app needs, so it
belongs in a framework we ship (beside `@desktop/forms`). Each entry names where the
editor does it today (`src/forms/main.tsx`) and what the framework piece would offer.
Kept up to date as the editor grows; platform gaps are in [WEAK-SPOTS.md](WEAK-SPOTS.md).

| # | piece | the editor's own version | the framework would offer |
|---|---|---|---|
| 1 | **Document model** | `#path`, `#saved`, `#dirty` (text ≠ last saved), New/Open/Save/Save As | a `Document` with `path`, `dirty`, `open()`, `save()`, `saveAs()`, `revert()`; events `onDirtyChange`, `onPathChange` |
| 2 | **Unsaved-changes guard** | `#mayDiscard(doing)` called from New, Open, Open Recent, drop, `onCloseQuery` | one guard wired to close, quit and replace-document, with Save / Don't Save / Cancel (needs WEAK-SPOTS #1, #5, #6) |
| 3 | **Window title from the document** | `#refresh()` builds `• name — Editor` and calls `window.setTitle` | title bound to the document (name, modified mark, app name); on macOS the native "edited" dot and proxy icon instead of a `•` |
| 4 | **Settings store** | `#settings`, `#settingsFile()`, `#saveSettings()`: JSON in the first `fs` root, read in `onCreate` | `settings.get/set` with a schema and defaults, kept per user in the app's own data folder (not `~/Documents`), written atomically |
| 5 | **Window state kept between runs** | size read in `formCreate`, written in `formClose` (and lost: WEAK-SPOTS #2, #3) | position, size, maximised state and screen kept per window by the host, with no app code |
| 6 | **Recent files** | `#remember`, `#showRecent`, five fixed menu items `recent0..4` | a `RecentFiles` list bound to a menu, kept in settings, with "Clear Menu"; and the OS's own recent list (macOS Dock, Windows Jump List) (needs WEAK-SPOTS #9) |
| 7 | **Open from the OS** | `formDropFiles` opens a dropped file | one "open this file" path for drop, Open…, Open Recent, double-click in Finder/Explorer (`onOpenFile`) and the command line |
| 8 | **Find and replace** | a hand-made bar: count, first line, Replace All on the text | a find bar control for memos: next/previous with selection, match case, whole word, replace one/all (needs WEAK-SPOTS #7, #8) |
| 9 | **Status bar fields** | one label with `path · lines · characters · modified` | a `statusbar` with fields (text, line:column, encoding, modified), bound to the document |
| 10 | **Standard menus** | File/Edit/View/Help written out, Edit items by role | `standardMenus({ file, edit, view, help })`: platform-correct order, names, shortcuts and roles (About and Quit in the app menu on macOS) |
| 11 | **Error reporting for host calls** | `code(error)` and a `dialog.message` per failure | typed errors (`EACCES`, `ENOENT`, …) with readable messages, and one `reportError(form, error)` |
| 12 | **Path helpers** | `basename(path)` | `path.basename/dirname/extname/join` on the desktop backend, OS-correct separators |
| 13 | **App icon** | `scripts/icon.py` draws a PNG; `<application icon>` names it | `lunar create` writes a default icon; `lunar icon <png>` checks size and writes every platform format |

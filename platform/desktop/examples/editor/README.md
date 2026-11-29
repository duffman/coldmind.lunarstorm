# editor

A text editor built on LunarStorm the way a user would build an app: `lunar create desktop`,
the default forms template, no platform changes. It exists to find where the platform falls
short; what it found is in [WEAK-SPOTS.md](WEAK-SPOTS.md).

What it does: File › New, Open…, Open Recent (five), Save, Save As…, Quit; Edit › Undo,
Redo, Cut, Copy, Paste, Select All (menu roles) and Find… (a find and replace bar: count,
first line, Replace All); View › Word Wrap; a title and status bar with the file name, lines,
characters and a modified mark; a file dropped on the window opens; closing with unsaved
changes asks to save first. Word wrap, recent files and the window size are kept in
`~/Documents/editor.settings.json`.

| file | what |
|---|---|
| `src/forms/main.tsx` | the editor window: every feature above |
| `src/forms/about.tsx` | Help › About Editor |
| `scripts/drive.py` | runs the editor under `lunar debug` with hidden windows and drives it over the automation socket; prints PASS/FAIL per feature |
| `WEAK-SPOTS.md` | the platform's weak spots, seen in runs or read in the code |
| `FRAMEWORK-NOTES.md` | what the editor wrote itself that a framework we ship should provide |
| `assets/icon.png`, `scripts/icon.py` | the app icon (1024 px) and the script that draws it |

```text
lunar debug                         run it, rebuilding and reloading on change
lunar build                         type-check and build build/editor.jbn
python3 -I scripts/drive.py         drive it (writes only under <repo>/.scratch/editor-run)
```

Decision: files outside the `fs` root (`~/Documents`) are refused by the host even when
picked in a dialog (WEAK-SPOTS #12); the root is kept as `lunar create` writes it.

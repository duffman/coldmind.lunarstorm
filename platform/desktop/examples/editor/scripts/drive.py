"""Drives the editor (this project) through `lunar debug` and the automation socket.

Run from anywhere: `python3 -I platform/desktop/examples/editor/scripts/drive.py` (needs a built
`lunar` in ~/.cargo-target/debug). Findings it checks are listed in ../WEAK-SPOTS.md.

The project is copied to .scratch/editor-run with its `fs` root set to .scratch/editor-run/data,
so nothing outside the repo is written. Windows stay hidden (LUNAR_HIDDEN_WINDOWS=1). Each
step prints PASS or FAIL with what it saw; the log of the app is .scratch/editor-run/<step>.log.
"""
import json
import os
import pathlib
import shutil
import socket
import subprocess
import time

SOURCE = pathlib.Path(__file__).resolve().parent.parent
ROOT = SOURCE.parents[3]
RUN = ROOT / ".scratch/editor-run"
DATA = RUN / "data"
LUNAR = pathlib.Path.home() / ".cargo-target/debug/lunar"
results = []


def report(name, ok, seen):
    """Records one step."""
    results.append((name, ok))
    print(f"{'PASS' if ok else 'FAIL'}  {name}: {seen}", flush=True)


class App:
    """`lunar debug` on the copied project, driven over its automation socket."""

    def __init__(self, step):
        self.sock = RUN / f"{step}.sock"
        self.sock.unlink(missing_ok=True)
        env = dict(os.environ, LUNAR_AUTOMATION=str(self.sock), LUNAR_HIDDEN_WINDOWS="1", NO_COLOR="1")
        self.log = open(RUN / f"{step}.log", "w")
        self.process = subprocess.Popen([str(LUNAR), "debug", str(RUN / "editor")], stdout=self.log, stderr=subprocess.STDOUT, env=env, start_new_session=True)
        until = time.time() + 60
        while time.time() < until:
            try:
                forms = self.ask({"op": "forms"})
                if any(f["name"] == "Main" and f["ready"] for f in forms.get("forms", [])):
                    time.sleep(0.5)  # formCreate runs after the page connects
                    return
            except OSError:
                pass
            time.sleep(0.2)
        raise RuntimeError(f"the editor did not get ready; see {self.log.name}")

    def ask(self, request, timeout=15):
        """Sends one request and returns the answer."""
        with socket.socket(socket.AF_UNIX) as s:
            s.settimeout(timeout)
            s.connect(str(self.sock))
            s.sendall((json.dumps(request) + "\n").encode())
            data = b""
            while not data.endswith(b"\n"):
                chunk = s.recv(65536)
                if not chunk:
                    break
                data += chunk
        return json.loads(data or b"{}")

    def text(self, control):
        """What a control shows."""
        return self.ask({"op": "text", "form": "Main", "control": control}).get("text")

    def title(self):
        """The main window's title."""
        return next((f["title"] for f in self.ask({"op": "forms"})["forms"] if f["name"] == "Main"), None)

    def wait(self, what, check, seconds=5):
        """Polls `what()` until `check` holds; returns the last value."""
        until = time.time() + seconds
        value = what()
        while not check(value) and time.time() < until:
            time.sleep(0.1)
            value = what()
        return value

    def exited(self, seconds):
        """Whether the process ended within `seconds`."""
        try:
            self.process.wait(seconds)
            return True
        except subprocess.TimeoutExpired:
            return False

    def stop(self):
        """Ends the app."""
        if self.process.poll() is None:
            os.killpg(self.process.pid, 9)
            self.process.wait()
        self.log.close()


def prepare():
    """Fresh copy of the project with its fs root in the scratch data folder, and one file to open."""
    shutil.rmtree(RUN, ignore_errors=True)
    shutil.copytree(SOURCE, RUN / "editor", ignore=shutil.ignore_patterns("build", ".lunar", "node_modules", "scripts"))
    DATA.mkdir(parents=True)
    project = RUN / "editor/lunar.project.json"
    config = json.loads(project.read_text())
    config["permissions"]["fs"] = [str(DATA)]
    project.write_text(json.dumps(config, indent=2))
    (DATA / "notes.txt").write_text("alpha beta\nbeta gamma\n")
    # Open Recent is the only way to open a file without a native dialog.
    (DATA / "editor.settings.json").write_text(json.dumps({"recent": [str(DATA / "notes.txt")]}))


def main():
    prepare()
    notes = DATA / "notes.txt"
    app = App("session")
    try:
        report("title of an untitled document", app.title() == "Untitled — Editor", app.title())
        status = app.text("status")
        report("status bar of an untitled document", status.startswith("Untitled · 0 lines"), status)

        app.ask({"op": "menu", "owner": "Main", "item": "recent0"})
        doc = app.wait(lambda: app.text("doc"), lambda t: t == notes.read_text())
        report("File › Open Recent opens notes.txt", doc == notes.read_text(), repr(doc))
        title = app.wait(app.title, lambda t: t == "notes.txt — Editor")
        report("title names the opened file", title == "notes.txt — Editor", title)

        app.ask({"op": "type", "form": "Main", "control": "doc", "text": "alpha beta\nbeta gamma\ndelta\n"})
        title = app.wait(app.title, lambda t: t.startswith("• "))
        report("typing marks the title modified", title == "• notes.txt — Editor", title)
        status = app.wait(lambda: app.text("status"), lambda s: "modified" in s)
        report("status bar shows lines and modified", "3 lines" in status and "modified" in status, status)

        app.ask({"op": "menu", "owner": "Main", "item": "find"})
        app.ask({"op": "type", "form": "Main", "control": "findText", "text": "beta"})
        app.ask({"op": "click", "form": "Main", "control": "findNext"})
        found = app.wait(lambda: app.text("findResult"), lambda s: s != "")
        report("Find counts matches and names the first line", found == "2 found, first on line 1", found)

        app.ask({"op": "type", "form": "Main", "control": "replaceText", "text": "BETA"})
        app.ask({"op": "click", "form": "Main", "control": "replaceAll"})
        doc = app.wait(lambda: app.text("doc"), lambda t: "BETA" in t)
        report("Replace All rewrites the document", doc == "alpha BETA\nBETA gamma\ndelta\n", repr(doc))

        app.ask({"op": "menu", "owner": "Main", "item": "save"})
        saved = app.wait(notes.read_text, lambda t: "BETA" in t)
        report("File › Save writes the open file", saved == "alpha BETA\nBETA gamma\ndelta\n", repr(saved))
        title = app.wait(app.title, lambda t: not t.startswith("• "))
        report("saving clears the modified mark", title == "notes.txt — Editor", title)

        app.ask({"op": "menu", "owner": "Main", "item": "wordWrap"})
        settings = app.wait(lambda: json.loads((DATA / "editor.settings.json").read_text()), lambda s: "wordWrap" in s)
        report("View › Word Wrap toggles and is kept", settings.get("wordWrap") is False, settings)

        app.ask({"op": "type", "form": "Main", "control": "doc", "text": "unsaved edit\n"})
        app.wait(app.title, lambda t: t.startswith("• "))
        app.ask({"op": "menu", "owner": "Main", "item": "quit"})
        quit_fast = app.exited(2)
        report("File › Quit with unsaved changes asks first", not quit_fast, "the app exited at once, no question" if quit_fast else "still running")
        settings = json.loads((DATA / "editor.settings.json").read_text())
        report("Quit runs formClose (window size kept)", "width" in settings, settings)
    finally:
        app.stop()

    app = App("cleanclose")
    try:
        app.ask({"op": "close", "form": "Main"})
        app.exited(5)
        settings = json.loads((DATA / "editor.settings.json").read_text())
        report("closing a clean window finishes formClose (window size kept)", "width" in settings, settings)
    finally:
        app.stop()

    app = App("closeguard")
    try:
        app.ask({"op": "menu", "owner": "Main", "item": "recent0"})
        app.wait(lambda: app.text("doc"), lambda t: t != "")
        app.ask({"op": "type", "form": "Main", "control": "doc", "text": "edit before close\n"})
        app.wait(app.title, lambda t: t.startswith("• "))
        app.ask({"op": "close", "form": "Main"})
        time.sleep(1)
        try:
            app.ask({"op": "forms"}, timeout=3)
            report("the app keeps answering while the unsaved-changes question is up", True, "answered")
        except OSError as error:
            report("the app keeps answering while the unsaved-changes question is up", False, f"no answer in 3 s ({error}): the native dialog blocks the UI thread")
        closed = app.exited(6)
        report("closing with unsaved changes stays open while the question is unanswered (6 s)", not closed,
               "closed: onCloseQuery passed its 3 s deadline" if closed else "still open, the question is up")
    finally:
        app.stop()

    failed = [name for name, ok in results if not ok]
    print(f"\n{len(results) - len(failed)} passed, {len(failed)} failed")


main()

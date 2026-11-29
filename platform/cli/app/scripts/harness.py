#!/usr/bin/env python3
"""Feature harness: runs every project and package feature on the real binaries.

Builds `lunar`, `lunarstorm-debug`, `lunarstorm-release` and `lunarstorm-pack`
once (or takes them from --bin-dir), then drives them the way a user does, with
packages from the real npm registry, the real `tsc` and real desktop windows:

  cli      new, the project screen, add, run, build (type-checked), the built
           .jbn, a type error, uninstalled packages, ci, the old lockfile name,
           list, remove
  desktop create
           lunar create desktop: the files it writes; the untouched starter
           builds type-checked, a type error in its form fails, lunar run opens
           its window and the page reaches the backend, lunar debug shows a
           source edit in the open window, the packed starter opens its window
  desktop  an app with a package: lunar run (release), lunar debug (from
           source) and the app packed by lunarstorm-pack with node_modules moved
           out of reach

Each check prints PASS or FAIL with what it saw; a failed check stops its own
section (the later checks there depend on it), the other section still runs.
Exit status: 0 when every check passed, 1 otherwise.

Decisions:
- Scratch goes to <repo>/.scratch/harness/ (git-ignored), emptied at start and
  kept afterwards for inspection.
- Packages: `kleur` (CommonJS and ESM through an exports map, typed) and
  `escape-string-regexp` (ESM only, typed). Both ship declarations, so the
  strict type check of a `lunar new` project passes on correct code.
- A desktop app is a process group (`lunar run` starts lunarstorm-debug), so it
  is started in its own session and the whole group is killed.

Usage: platform/cli/app/scripts/harness.py [--bin-dir DIR] [--only cli|desktop]
"""

import argparse
import json
import os
import platform
import shutil
import signal
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[4]
WORK = ROOT / ".scratch" / "harness"

# The CLI program: both packages, printed without color.
PROGRAM = """import kleur from 'kleur';
import escapeStringRegexp from 'escape-string-regexp';

kleur.enabled = false;
console.log(kleur.bold(escapeStringRegexp('lunar.storm')));
"""
PROGRAM_OUTPUT = "lunar\\.storm"

# The desktop page: in.txt through the package into out.txt, through api.fs.
PAGE = """import { api } from '@lunarstorm/api';
import escapeStringRegexp from 'escape-string-regexp';

(async () => {
  const text: string = await api.fs.readText('in.txt');
  await api.fs.writeText('out.txt', escapeStringRegexp(text));
})();
"""
# The desktop backend: it calls the package as it starts.
BACKEND = """import { serve } from '@desktop/bridge';
import escapeStringRegexp from 'escape-string-regexp';

const pattern: string = escapeStringRegexp('a.b');
serve((_message: unknown) => (pattern.length > 0 ? undefined : undefined));
"""
DESKTOP_INPUT = "a.b"
DESKTOP_OUTPUT = "a\\.b"

# What `lunar create desktop` writes, besides generated node_modules/ and .lunar/.
STARTER_FILES = {".gitignore", "README.md", "lunar.project.json", "src/app.tsx", "src/forms/main.tsx", "tsconfig.json"}
# The starter form's caption, which is its window's title.
STARTER_TITLE = "Lunarstorm"
# The host's line once a window's page has run and reached its backend.
CONNECTED = "Main: WebView connected over IPC (backend epoch 1, loaded"

# Lists the titles of the on-screen windows owned by the given pids, one per line.
# Decision: CoreGraphics through a Swift tool compiled once per run; a window's
# title is what the starter shows of itself without UI scripting, which needs the
# Accessibility permission. Titles need Screen Recording; without it they are empty.
WINDOWS_SWIFT = """import CoreGraphics
let pids = Set(CommandLine.arguments.dropFirst().compactMap { Int($0) })
let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as? [[String: Any]] ?? []
for w in list where pids.contains(w[kCGWindowOwnerPID as String] as? Int ?? -1) && (w[kCGWindowLayer as String] as? Int) == 0 {
  print(w[kCGWindowName as String] as? String ?? "")
}
"""


class Failed(Exception):
    """A check saw something other than what the feature promises."""


class Harness:
    """The binaries, the results so far, and helpers to run them."""

    def __init__(self, binaries):
        self.lunar = binaries / "lunar"
        self.release = binaries / "lunarstorm-release"
        self.pack = binaries / "lunarstorm-pack"
        self.results = []

    def run(self, cwd, *args, env=None):
        """Runs lunar; returns (status, stdout, stderr)."""
        environment = dict(os.environ, NO_COLOR="1", **(env or {}))
        environment.pop("LUNARSTORM_DEVELOPER_KEY", None)
        done = subprocess.run([str(self.lunar), *map(str, args)], cwd=cwd, env=environment, capture_output=True, text=True, timeout=600)
        return done.returncode, done.stdout, done.stderr

    def ok(self, cwd, *args):
        """Runs lunar and fails the check unless it exits 0; returns stdout."""
        status, out, err = self.run(cwd, *args)
        expect(status == 0, f"`lunar {' '.join(map(str, args))}` exited {status}", out + err)
        return out

    def section(self, name, checks):
        """Runs checks in order; the first failure ends the section."""
        print(f"\n== {name}", flush=True)
        for index, (title, check) in enumerate(checks):
            started = time.time()
            try:
                detail = check() or ""
            except Failed as failure:
                self.record("FAIL", name, title, str(failure), started)
                for later, _ in checks[index + 1:]:
                    self.record("NOT RUN", name, later, f"after the failure of: {title}", None)
                return
            except Exception as error:  # a crash in the check is a failure too
                self.record("FAIL", name, title, f"{type(error).__name__}: {error}", started)
                for later, _ in checks[index + 1:]:
                    self.record("NOT RUN", name, later, f"after the failure of: {title}", None)
                return
            self.record("PASS", name, title, detail, started)

    def record(self, verdict, section, title, detail, started):
        """Prints and keeps one result."""
        took = f" ({time.time() - started:.1f}s)" if started else ""
        print(f"{verdict:8} {title}{took}", flush=True)
        for line in detail.strip().splitlines()[:30]:
            print(f"         {line}")
        self.results.append((verdict, section, title))


def expect(condition, message, seen=""):
    """Fails the current check with what was seen."""
    if not condition:
        raise Failed(f"{message}\n--- seen ---\n{seen.strip()}" if seen.strip() else message)


def project_file(directory):
    """The parsed lunar.project.json of a project."""
    return json.loads((directory / "lunar.project.json").read_text())


def wait_for(path, seconds):
    """The text of a file once it exists; fails after `seconds`."""
    deadline = time.time() + seconds
    while time.time() < deadline:
        if path.is_file():
            return path.read_text()
        time.sleep(0.1)
    raise Failed(f"{path} was not written within {seconds}s")


def run_app(command, out, seconds=90):
    """Starts a desktop app in its own process group, waits for out, kills the group."""
    if out.exists():
        out.unlink()
    log = open(out.with_suffix(".log"), "w")
    process = subprocess.Popen([str(part) for part in command], stdout=log, stderr=subprocess.STDOUT, start_new_session=True)
    try:
        return wait_for(out, seconds)
    except Failed as failure:
        log.flush()
        raise Failed(f"{failure}\n--- app output ---\n{out.with_suffix('.log').read_text()[-3000:]}")
    finally:
        try:
            os.killpg(process.pid, signal.SIGKILL)
        except ProcessLookupError:
            pass
        process.wait()
        log.close()


class Window:
    """A desktop app started in its own process group, seen through its windows and log."""

    tool = None  # the compiled WINDOWS_SWIFT, built on first use

    def __init__(self, command, log):
        """Starts `command`, its output going to `log`."""
        if Window.tool is None:
            source, Window.tool = WORK / "windows.swift", WORK / "windows"
            source.write_text(WINDOWS_SWIFT)
            subprocess.run(["swiftc", "-O", "-o", str(Window.tool), str(source)], check=True, capture_output=True)
        self.log_path = log
        self.log = open(log, "w")
        self.process = subprocess.Popen([str(part) for part in command], stdout=self.log, stderr=subprocess.STDOUT, start_new_session=True)

    def titles(self):
        """The titles of the group's on-screen windows (`lunar` starts lunarstorm-debug as a child)."""
        pids = subprocess.run(["pgrep", "-g", str(self.process.pid)], capture_output=True, text=True).stdout.split()
        listed = subprocess.run([str(Window.tool), *pids], capture_output=True, text=True).stdout
        return [line for line in listed.splitlines()]

    def output(self):
        """What the app printed so far."""
        self.log.flush()
        return self.log_path.read_text()

    def wait(self, what, seen, seconds=90):
        """Polls `seen()` until it is truthy; fails with the titles and the app output."""
        deadline = time.time() + seconds
        while time.time() < deadline:
            found = seen()
            if found:
                return found
            if self.process.poll() is not None:
                break
            time.sleep(0.25)
        titles = self.titles()
        hint = "\n(windows without titles: grant Screen Recording to this terminal)" if titles and not any(titles) else ""
        raise Failed(f"{what}: not seen within {seconds}s; windows {titles!r}{hint}\n--- app output ---\n{self.output()[-3000:]}")

    def wait_title(self, title, seconds=90):
        """Waits for a window titled `title`."""
        return self.wait(f"a window titled {title!r}", lambda: title in self.titles(), seconds) and title

    def wait_connected(self, seconds=90):
        """Waits for the page to reach its backend; returns that log line."""
        line = lambda: next((l.strip() for l in self.output().splitlines() if CONNECTED in l), None)
        return self.wait("the page connected to its backend", line, seconds)

    def stop(self):
        """Kills the whole group."""
        try:
            os.killpg(self.process.pid, signal.SIGKILL)
        except ProcessLookupError:
            pass
        self.process.wait()
        self.log.close()


def pack_app(h, project, out):
    """Packs a built app with lunarstorm-pack; returns (bundle, its executable)."""
    done = subprocess.run([str(h.pack), str(project), "--runtime", str(h.release), "--out", str(out)], capture_output=True, text=True, timeout=600)
    expect(done.returncode == 0, f"lunarstorm-pack exited {done.returncode}", done.stdout + done.stderr)
    bundle = Path(done.stdout.strip().splitlines()[-1])
    executables = list((bundle / "Contents" / "MacOS").iterdir()) if bundle.suffix == ".app" else [bundle]
    return bundle, executables[0]


def starter_checks(h):
    """`lunar create desktop` and the starter it writes, untouched, in real windows."""
    base = WORK / "starter"
    project = base / "starter"
    form = project / "src" / "forms" / "main.tsx"

    def create():
        base.mkdir(parents=True)
        out = h.ok(base, "create", "desktop", "starter")
        files = {str(p.relative_to(project)) for p in project.rglob("*") if p.is_file() and p.relative_to(project).parts[0] not in ("node_modules", ".lunar")}
        expect(files == STARTER_FILES, f"lunar create desktop wrote {sorted(files)}, expected {sorted(STARTER_FILES)}", out)
        written = project_file(project)
        expected = {"name": "starter", "type": "app", "main": "src/app.tsx", "forms": True}
        expect(all(written.get(key) == value for key, value in expected.items()), "lunar.project.json", json.dumps(written, indent=2))
        expect(STARTER_TITLE in form.read_text(), f"the starter form has no caption {STARTER_TITLE!r}", form.read_text())
        return f"{out.strip()}\n{json.dumps(written)}"

    def screen():
        out = h.ok(project, "--help")
        expect("THIS PROJECT" in out and "starter" in out, "the project screen of the starter", out)
        return "THIS PROJECT shown for starter"

    def build():
        status, out, err = h.run(project, "build")
        expect(status == 0, f"lunar build exited {status}", out + err)
        expect("type check skipped" not in err, "the type check was skipped", err)
        expect((project / "build" / "starter.jbn").is_file(), "no build/starter.jbn", err)
        expect((project / ".lunar" / "types" / "forms.d.ts").is_file(), "no .lunar/types/forms.d.ts for the form code")
        return err.strip()

    def type_error():
        source = form.read_text()
        broken = source.replace("this.greeting.caption = `Hello ×${this.#count}`;", "this.greeting.caption = this.#count;")
        expect(broken != source, "the starter's greetClick changed; update the harness", source)
        form.write_text(broken)
        try:
            status, out, err = h.run(project, "build")
        finally:
            form.write_text(source)
        expect(status == 1 and "TS2322" in err and "main.tsx" in err, f"a type error in the form: lunar build exited {status}", out + err)
        return next(line.strip() for line in err.splitlines() if "TS2322" in line)

    def run_release():
        window = Window([h.lunar, "run", project], base / "run.log")
        try:
            title = window.wait_title(STARTER_TITLE)
            line = window.wait_connected()
        finally:
            window.stop()
        return f"window {title!r}\n{line}"

    def debug_edit():
        source = form.read_text()
        edited = source.replace(f'caption="{STARTER_TITLE}"', 'caption="Edited by the harness"')
        window = Window([h.lunar, "debug", project], base / "debug.log")
        try:
            window.wait_title(STARTER_TITLE)
            line = window.wait_connected()
            form.write_text(edited)
            window.wait_title("Edited by the harness", 60)
        finally:
            window.stop()
            form.write_text(source)
        return f"{line}\nwindow {STARTER_TITLE!r} → 'Edited by the harness' after the source edit"

    def packed():
        h.ok(project, "build")
        bundle, executable = pack_app(h, project, base / "pack")
        window = Window([executable], base / "packed.log")
        try:
            title = window.wait_title(STARTER_TITLE)
            line = window.wait_connected()
        finally:
            window.stop()
        return f"{bundle.name}: window {title!r}\n{line}"

    return [
        ("lunar create desktop starter: the files and lunar.project.json", create),
        ("project screen of the starter", screen),
        ("lunar build: the untouched starter, type-checked", build),
        ("lunar build: a type error in the form fails with TS2322", type_error),
        ("lunar run: the starter's window opens and its page reaches the backend", run_release),
        ("lunar debug: a source edit reaches the open window", debug_edit),
        ("lunarstorm-pack: the packed starter opens its window", packed),
    ]


def cli_checks(h):
    """The CLI program's checks, in order."""
    base = WORK / "cli"
    app = base / "app"

    def new():
        base.mkdir(parents=True)
        h.ok(base, "new", "app")
        expect((app / "lunar.project.json").is_file(), "no lunar.project.json")
        expect(not (app / "package.json").exists(), "lunar new wrote a package.json")
        return f"type={project_file(app)['type']} compilerOptions.strict={project_file(app)['compilerOptions']['strict']}"

    def screen_without_packages():
        out = h.ok(app, "--help")
        expect("THIS PROJECT" in out, "no project screen", out)
        expect(" declared · " not in out, "a dependencies row without dependencies", out)
        return "THIS PROJECT shown, no dependencies row"

    def add():
        h.ok(app, "add", "kleur", "escape-string-regexp")
        deps = project_file(app).get("dependencies", {})
        expect(set(deps) == {"kleur", "escape-string-regexp"}, "dependencies in lunar.project.json", json.dumps(deps))
        expect(not (app / "package.json").exists(), "add wrote a package.json")
        expect((app / "lunar-lock.json").is_file(), "no lunar-lock.json")
        for name in deps:
            expect((app / "node_modules" / name / "package.json").is_file(), f"{name} not in node_modules")
        return json.dumps(deps)

    def screen_installed():
        out = h.ok(app, "--help")
        expect("2 declared · installed · lunar-lock.json" in out, "dependencies row", out)
        return next(line.strip() for line in out.splitlines() if " declared · " in line)

    def run():
        (app / "index.ts").write_text(PROGRAM)
        out = h.ok(app, "run")
        expect(out.strip() == PROGRAM_OUTPUT, f"lunar run printed {out.strip()!r}, expected {PROGRAM_OUTPUT!r}", out)
        return out.strip()

    def build():
        status, out, err = h.run(app, "build")
        expect(status == 0, f"lunar build exited {status}", out + err)
        expect("type check skipped" not in err, "the type check was skipped", err)
        expect((app / "build" / "app.jbn").is_file(), "no build/app.jbn", err)
        return err.strip()

    def built_package():
        out = h.ok(base, "run", "--trust", app / "build" / "trust.json", app / "build" / "app.jbn")
        expect(out.strip() == PROGRAM_OUTPUT, f"the .jbn printed {out.strip()!r}", out)
        return out.strip()

    def type_error():
        (app / "index.ts").write_text("import escapeStringRegexp from 'escape-string-regexp';\n\nconst n: number = escapeStringRegexp('x');\nconsole.log(n);\n")
        status, out, err = h.run(app, "build")
        (app / "index.ts").write_text(PROGRAM)
        expect(status == 1 and "TS2322" in err, f"a type error: lunar build exited {status}", out + err)
        return next(line.strip() for line in err.splitlines() if "TS2322" in line)

    def not_installed():
        shutil.rmtree(app / "node_modules")
        lines = []
        for command in ("run", "build"):
            status, out, err = h.run(app, command)
            expect(status == 1 and "run `lunar install`" in err and "kleur" in err, f"lunar {command} without node_modules exited {status}", out + err)
            lines.append(f"lunar {command}: {err.strip()}")
        screen = h.ok(app, "--help")
        expect("2 missing" in screen and "lunar install" in screen, "the project screen with missing packages", screen)
        return "\n".join(lines)

    def ci():
        lock = (app / "lunar-lock.json").read_bytes()
        out = h.ok(app, "ci")
        expect((app / "lunar-lock.json").read_bytes() == lock, "ci changed lunar-lock.json")
        expect(h.ok(app, "run").strip() == PROGRAM_OUTPUT, "lunar run after ci")
        return out.strip()

    def old_lockfile():
        (app / "lunar-lock.json").rename(app / "rustnpm-lock.json")
        h.ok(app, "install")
        expect((app / "lunar-lock.json").is_file() and not (app / "rustnpm-lock.json").exists(), "install did not replace rustnpm-lock.json", "\n".join(sorted(p.name for p in app.iterdir())))
        return "rustnpm-lock.json → lunar-lock.json"

    def list_and_remove():
        listed = h.ok(app, "list")
        expect("kleur@" in listed and "escape-string-regexp@" in listed, "lunar list", listed)
        h.ok(app, "remove", "kleur")
        deps = project_file(app).get("dependencies", {})
        expect("kleur" not in deps and not (app / "node_modules" / "kleur").exists(), "lunar remove kleur", json.dumps(deps))
        return listed.strip()

    return [
        ("lunar new app: one lunar.project.json", new),
        ("project screen: no dependencies row", screen_without_packages),
        ("lunar add kleur escape-string-regexp (registry.npmjs.org)", add),
        ("project screen: 2 declared · installed", screen_installed),
        ("lunar run: the program uses both packages", run),
        ("lunar build: type-checked, build/app.jbn", build),
        ("lunar run --trust build/app.jbn", built_package),
        ("lunar build: a type error fails with TS2322", type_error),
        ("node_modules removed: run and build name the packages, screen offers lunar install", not_installed),
        ("lunar ci: the locked packages back, the program runs", ci),
        ("lunar install: rustnpm-lock.json becomes lunar-lock.json", old_lockfile),
        ("lunar list, lunar remove kleur", list_and_remove),
    ]


def desktop_checks(h):
    """The desktop app's checks, in order."""
    base = WORK / "desktop"
    project, data = base / "app", base / "data"
    out = data / "out.txt"

    def create():
        for directory in (project / "src" / "backend", project / "frontend" / "src", data):
            directory.mkdir(parents=True)
        (project / "lunar.project.json").write_text(json.dumps({
            "schema": 1, "name": "harness-app", "version": "0.1.0", "type": "app",
            "backend": {"entry": "src/backend/main.ts"},
            "frontend": {"root": "frontend"},
            "windows": [{"name": "Main", "caption": "Harness", "width": 320, "height": 200}],
            "permissions": {"fs": [str(data)], "hostapi": ["fs"]},
        }, indent=2))
        (project / "src" / "backend" / "main.ts").write_text(BACKEND)
        (project / "frontend" / "index.html").write_text('<!doctype html><meta charset="utf-8"><title>harness</title><script type="module" src="./src/main.ts"></script>\n')
        (project / "frontend" / "src" / "main.ts").write_text(PAGE)
        (data / "in.txt").write_text(DESKTOP_INPUT)
        h.ok(project, "add", "escape-string-regexp")
        expect("escape-string-regexp" in project_file(project).get("dependencies", {}), "dependencies", json.dumps(project_file(project)))
        return json.dumps(project_file(project)["dependencies"])

    def run_release():
        text = run_app([h.lunar, "run", project], out)
        expect(text == DESKTOP_OUTPUT, f"out.txt is {text!r}, expected {DESKTOP_OUTPUT!r}")
        return f"out.txt = {text}"

    def debug():
        text = run_app([h.lunar, "debug", project], out)
        expect(text == DESKTOP_OUTPUT, f"out.txt is {text!r}")
        return f"out.txt = {text}"

    def packed():
        h.ok(project, "build")
        bundle, executable = pack_app(h, project, base / "pack")
        (project / "node_modules").rename(base / "node_modules.away")
        try:
            text = run_app([executable], out)
        finally:
            (base / "node_modules.away").rename(project / "node_modules")
        expect(text == DESKTOP_OUTPUT, f"out.txt is {text!r}")
        return f"{bundle.name}: out.txt = {text}, node_modules out of reach"

    return [
        ("desktop app + lunar add escape-string-regexp", create),
        ("lunar run: the release package opens and uses the package", run_release),
        ("lunar debug: built from source, uses the package", debug),
        ("lunarstorm-pack: the packed app runs without node_modules", packed),
    ]


def binaries(args):
    """The directory holding the four binaries, building them unless --bin-dir."""
    if args.bin_dir:
        return args.bin_dir.resolve()
    print("+ cargo build -p lunarstorm -p lunarstorm-platform -p lunarstorm-pack --bins", flush=True)
    subprocess.run(["cargo", "build", "-p", "lunarstorm", "-p", "lunarstorm-platform", "-p", "lunarstorm-pack", "--bins"], cwd=ROOT, check=True)
    metadata = json.loads(subprocess.check_output(["cargo", "metadata", "--format-version", "1", "--no-deps"], cwd=ROOT))
    return Path(metadata["target_directory"]) / "debug"


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--bin-dir", type=Path, help="use already built binaries from this directory")
    parser.add_argument("--only", choices=["cli", "desktop"], help="run one section")
    args = parser.parse_args()
    os.environ["PATH"] = str(ROOT / "node_modules" / ".bin") + os.pathsep + os.environ.get("PATH", "")
    if shutil.which("tsc") is None:
        parser.error("tsc is required (the type checks): run pnpm install")
    h = Harness(binaries(args))
    for tool in (h.lunar, h.release, h.pack):
        if not tool.is_file():
            parser.error(f"missing {tool}")
    shutil.rmtree(WORK, ignore_errors=True)
    WORK.mkdir(parents=True)

    if args.only in (None, "cli"):
        h.section("cli", cli_checks(h))
    if args.only in (None, "desktop"):
        if platform.system() == "Darwin":
            h.section("desktop create", starter_checks(h))
            h.section("desktop", desktop_checks(h))
        else:
            h.record("NOT RUN", "desktop", "desktop sections", "they pack and launch macOS apps", None)

    counts = {verdict: sum(1 for result in h.results if result[0] == verdict) for verdict in ("PASS", "FAIL", "NOT RUN")}
    print(f"\n{counts['PASS']} passed, {counts['FAIL']} failed, {counts['NOT RUN']} not run; scratch: {WORK}")
    return 0 if counts["FAIL"] == 0 and counts["NOT RUN"] == 0 else 1


if __name__ == "__main__":
    sys.exit(main())

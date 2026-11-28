#!/usr/bin/env python3
"""Create, build, package and launch the notes app on macOS, then verify Save."""

import argparse
import json
import os
import platform
from pathlib import Path
import shlex
import shutil
import subprocess
import tempfile
import time


ROOT = Path(__file__).resolve().parents[4]


def run(*args):
    print("+ " + shlex.join(str(arg) for arg in args), flush=True)
    subprocess.run([str(arg) for arg in args], cwd=ROOT, check=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bin-dir", type=Path, help="use already built or installed tools")
    parser.add_argument("--profile", default="dev", help="Cargo profile when building tools (default: dev)")
    args = parser.parse_args()
    if platform.system() != "Darwin":
        parser.error("this smoke check launches a macOS app")
    os.environ["PATH"] = str(ROOT / "node_modules/.bin") + os.pathsep + os.environ.get("PATH", "")
    if shutil.which("tsc") is None:
        parser.error("TypeScript is required for this check; run pnpm install first")

    if args.bin_dir:
        binaries = args.bin_dir.resolve()
    else:
        run("cargo", "build", "--locked", "--profile", args.profile,
            "-p", "lunarstorm", "-p", "lunarstorm-platform", "-p", "lunarstorm-pack", "--bins")
        metadata = json.loads(subprocess.check_output(
            ["cargo", "metadata", "--format-version", "1", "--no-deps"], cwd=ROOT))
        profile_dir = "debug" if args.profile == "dev" else args.profile
        binaries = Path(metadata["target_directory"]) / profile_dir

    lunar = binaries / "lunar"
    pack = binaries / "lunarstorm-pack"
    runtime = binaries / "lunarstorm-release"
    for binary in (lunar, pack, runtime):
        if not binary.is_file():
            parser.error(f"missing tool {binary}")

    with tempfile.TemporaryDirectory(prefix="lunarstorm-desktop-smoke-") as scratch:
        base = Path(scratch)
        project = base / "notes"
        data = base / "data"
        data.mkdir()
        run(lunar, "project", "app", "create", project)
        manifest_path = project / "lunar.project.json"
        manifest = json.loads(manifest_path.read_text())
        manifest["permissions"]["fs"] = [str(data)]
        manifest_path.write_text(json.dumps(manifest, indent=2) + "\n")

        # Exercise the template's Save handler through its generated HostApi client.
        frontend = project / "frontend/src/main.ts"
        with frontend.open("a") as source:
            source.write("\nnote.value = 'saved by the packaged notes app';\n"
                         "document.querySelector<HTMLButtonElement>('#save')!.click();\n")
        run(lunar, "build", project)
        run(pack, project, "--runtime", runtime, "--out", base / "release")
        executable = base / "release/notes.app/Contents/MacOS/notes"
        expected = "saved by the packaged notes app"
        saved = data / "note.txt"
        with (base / "app.log").open("w+") as log:
            app = subprocess.Popen([str(executable)], stdout=log, stderr=log)
            try:
                deadline = time.monotonic() + 30
                while time.monotonic() < deadline:
                    if saved.exists() and saved.read_text() == expected:
                        print("Packaged notes app saved note.txt through @lunarstorm/api", flush=True)
                        return
                    if app.poll() is not None:
                        break
                    time.sleep(0.1)
                log.seek(0)
                raise RuntimeError(f"packaged app did not save the note (exit {app.poll()})\n{log.read()}")
            finally:
                if app.poll() is None:
                    app.terminate()
                    try:
                        app.wait(timeout=5)
                    except subprocess.TimeoutExpired:
                        app.kill()
                        app.wait()


if __name__ == "__main__":
    main()

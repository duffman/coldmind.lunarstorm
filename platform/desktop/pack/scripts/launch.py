#!/usr/bin/env python3
"""Create the desktop starter, build it, pack it for this OS and start it; pass when its page
connects to the backend (the `WebView connected over IPC` log line).

Plan desktop, phase 4: the Windows and Linux release path in CI. macOS runs the same flow in
the feature harness (`platform/cli/app/scripts/harness.py`), which also reads the window title.
Decision: the check is the connect log line, not pixels or a title, so it works headless (Linux
under `xvfb-run`) and on Windows without UI automation.

Usage: launch.py --bin-dir <dir with lunar, lunarstorm-pack, lunarstorm-release>
"""

import argparse
import os
from pathlib import Path
import platform
import shutil
import subprocess
import sys
import tempfile
import time

# The line the desktop host prints once a form's page has said hello (ui/mod.rs).
CONNECTED = "Main: WebView connected over IPC"
# Seconds the app gets to open its window and connect.
DEADLINE = 90


def run(*args, cwd):
    """Runs a command, echoing it; exits on failure.

    @param args the command and its arguments.
    @param cwd the working directory.
    """
    print("+ " + " ".join(str(a) for a in args), flush=True)
    subprocess.run([str(a) for a in args], cwd=cwd, check=True)


def executable(binaries, name):
    """The path of a built tool, with `.exe` on Windows.

    @param binaries the directory of built tools.
    @param name the tool's name.
    @return its path; exits when it is missing.
    """
    path = binaries / (name + (".exe" if os.name == "nt" else ""))
    if not path.is_file():
        sys.exit(f"launch.py: missing tool {path}")
    return path


def packed_executable(bundle):
    """The program to start inside what lunarstorm-pack wrote.

    @param bundle the path lunarstorm-pack printed (`.app`, `.exe` or a Linux directory).
    @return the executable.
    """
    if bundle.suffix == ".app":
        return next((bundle / "Contents" / "MacOS").iterdir())
    if bundle.is_dir():
        return bundle / bundle.name
    return bundle


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bin-dir", type=Path, required=True, help="directory of the built tools")
    args = parser.parse_args()
    binaries = args.bin_dir.resolve()
    lunar, pack, runtime = (executable(binaries, n) for n in ("lunar", "lunarstorm-pack", "lunarstorm-release"))
    with tempfile.TemporaryDirectory(prefix="lunar-launch-") as scratch:
        base = Path(scratch)
        project = base / "starter"
        run(lunar, "create", "desktop", "starter", cwd=base)
        run(lunar, "build", cwd=project)
        done = subprocess.run([str(pack), str(project), "--runtime", str(runtime), "--out", str(base / "pack")], capture_output=True, text=True)
        if done.returncode != 0:
            sys.exit(f"lunarstorm-pack exited {done.returncode}\n{done.stdout}{done.stderr}")
        program = packed_executable(Path(done.stdout.strip().splitlines()[-1]))
        command = [str(program)]
        if platform.system() == "Linux" and not os.environ.get("DISPLAY"):
            if shutil.which("xvfb-run") is None:
                sys.exit("launch.py: no DISPLAY and no xvfb-run")
            command = ["xvfb-run", "-a"] + command
        log_path = base / "app.log"
        with log_path.open("w+") as log:
            print("+ " + " ".join(command), flush=True)
            app = subprocess.Popen(command, stdout=log, stderr=subprocess.STDOUT)
            try:
                deadline = time.monotonic() + DEADLINE
                while time.monotonic() < deadline:
                    text = log_path.read_text(errors="replace")
                    line = next((l for l in text.splitlines() if CONNECTED in l), None)
                    if line:
                        print(line, flush=True)
                        return
                    if app.poll() is not None:
                        sys.exit(f"the packed starter exited {app.returncode} before connecting\n{text}")
                    time.sleep(0.25)
                sys.exit(f"no {CONNECTED!r} within {DEADLINE} s\n{log_path.read_text(errors='replace')}")
            finally:
                app.kill()
                app.wait()


if __name__ == "__main__":
    main()

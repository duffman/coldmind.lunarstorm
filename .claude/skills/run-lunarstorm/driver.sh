#!/bin/sh
# Builds, launches and drives the Lunarstorm binaries. Run from anywhere in the repo.
#
#   driver.sh build [--fresh]           debug build of lunar, lunarstorm-web, lunarstorm-debug,
#                                       lunarstorm-release, lunarstorm-pack, lunarstorm-build;
#                                       --fresh rebuilds every workspace crate from this checkout
#   driver.sh cli                       lunar smoke: --version, -e, a script file using node:fs
#   driver.sh pipeline <project> [out]  the old forms pipeline: lunarstorm-build <project> <out>
#                                       (default .scratch/run-lunarstorm/dist)
#   driver.sh runtime-ipc               workers + lunarstorm:ipc through runtime/event-loop-runtime/examples/ipc-demo.rs
#   driver.sh project                   lunar create cli -> lunar build (.jbn) -> run --trust
#   driver.sh harness [args...]         platform/cli/app/scripts/harness.py: every project and
#                                       package feature on the real binaries (--only cli|desktop)
#   driver.sh web <dir> [steps...]     serve a built dir (zebra.json) or a lunar.project.json forms app with lunarstorm-web, keep it
#                                       running, and run driver.mjs steps against it (open is implied)
#   driver.sh desktop <dir> [png]       open <dir> in lunarstorm-debug, wait for its window, capture it
#   driver.sh smoke                     all of the above on the example app, screenshots included
#   driver.sh stop                      stop what web/desktop started
#
# State (pids, url, logs, screenshots) lives in <repo>/.scratch/run-lunarstorm/.
set -eu

repo=$(cd "$(dirname "$0")/../../.." && pwd)
cd "$repo"
state=.scratch/run-lunarstorm
mkdir -p "$state"
bin="$(cargo metadata --format-version 1 --no-deps | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')/debug"
here=.claude/skills/run-lunarstorm

# Prints the on-screen window ids of a process, one per line (CoreGraphics, layer 0).
window_ids() {
  swift - "$1" <<'EOF'
import CoreGraphics
let pid = Int(CommandLine.arguments[1])!
let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as! [[String: Any]]
for w in list where (w[kCGWindowOwnerPID as String] as? Int) == pid && (w[kCGWindowLayer as String] as? Int) == 0 {
  print(w[kCGWindowNumber as String]!)
}
EOF
}

# Kills the process whose pid is in file $1, if any.
stop_pid() {
  [ -f "$1" ] && kill "$(cat "$1")" 2>/dev/null || true
  rm -f "$1"
}

cmd=${1:-}
[ $# -gt 0 ] && shift
case "$cmd" in
  build)
    # Decision: `--fresh` touches every tracked crate root (lib.rs, main.rs, src/bin/*.rs).
    # Worktrees under .worktrees/ share ~/.cargo-target and write the same artifacts, and
    # cargo then takes another branch's build as fresh for this checkout (seen: `lunar
    # --help` showing the cli-package-help layout on main, failing two help tests).
    # Touching one file per crate rebuilds each workspace crate from these sources;
    # registry crates are untouched.
    if [ "${1:-}" = --fresh ]; then
      git ls-files '*/src/lib.rs' '*/src/main.rs' '*/src/bin/*.rs' | grep -v '^\(_trash\|\.archive\)/' | xargs touch
    fi
    cargo build --bin lunar --bin lunarstorm-web --bin lunarstorm-debug --bin lunarstorm-release --bin lunarstorm-pack --bin lunarstorm-build
    ;;
  cli)
    "$bin/lunar" --version
    "$bin/lunar" -e 'console.log("eval", 1 + 2)'
    printf 'import { readFileSync } from "node:fs";\nconsole.log("file", readFileSync("package.json", "utf8").length > 0);\n' > "$state/smoke.mjs"
    "$bin/lunar" run "$state/smoke.mjs"
    ;;
  pipeline)
    # Fix: `lunar build` builds lunar.project.json projects and has no -p/-o since
    # lunarstorm-development replaced the pipeline package ("unknown option '-p'");
    # the old forms pipeline is its own binary now.
    "$bin/lunarstorm-build" "$1" "${2:-$state/dist}"
    ;;
  runtime-ipc)
    # Workers and lunarstorm:ipc are off in the CLI host (IPC = WORKERS = false); this
    # example host turns both on.
    cargo run -q -p lunarstorm-event-loop-runtime --example ipc-demo
    ;;
  project)
    # create -> build (type check, signed .jbn with a per-project dev key) -> run it trusted.
    rm -rf "$state/hello"
    "$bin/lunar" create cli "$state/hello"
    "$bin/lunar" build "$state/hello"
    "$bin/lunar" run --trust "$state/hello/build/trust.json" "$state/hello/build/hello.jbn"
    ;;
  web)
    dir=$1; shift
    stop_pid "$state/web.pid"
    "$bin/lunarstorm-web" "$dir" --port 0 > "$state/web.url" 2> "$state/web.log" &
    echo $! > "$state/web.pid"
    i=0; while [ ! -s "$state/web.url" ] && [ $i -lt 40 ]; do sleep 0.25; i=$((i + 1)); done
    [ -s "$state/web.url" ] || { cat "$state/web.log"; stop_pid "$state/web.pid"; exit 1; }
    url=$(cat "$state/web.url")
    echo "serving $dir at $url (pid $(cat "$state/web.pid"))"
    if [ $# -gt 0 ]; then node "$here/driver.mjs" open "$url/" "$@"; fi
    ;;
  desktop)
    dir=$1; png=${2:-$state/desktop.png}
    stop_pid "$state/desktop.pid"
    "$bin/lunarstorm-debug" "$dir" > "$state/desktop.log" 2>&1 &
    echo $! > "$state/desktop.pid"
    id=; i=0
    while [ -z "$id" ] && [ $i -lt 30 ]; do sleep 0.5; id=$(window_ids "$(cat "$state/desktop.pid")" | head -1); i=$((i + 1)); done
    [ -n "$id" ] || { echo "no window after 15 s"; cat "$state/desktop.log"; exit 1; }
    echo "window $id open (pid $(cat "$state/desktop.pid")); log: $state/desktop.log"
    if screencapture -x -o -l"$id" "$png" 2>/dev/null; then
      echo "shot $png"
    else
      echo "screencapture refused: grant Screen Recording to this terminal (System Settings > Privacy & Security)"
      exit 3
    fi
    ;;
  harness)
    exec python3 "$repo/platform/cli/app/scripts/harness.py" "$@"
    ;;
  smoke)
    "$0" build
    "$0" cli
    "$0" pipeline platform/desktop/types/app
    "$0" web platform/desktop/examples/app \
      wait .vcl-statusbar Ready shot "$state/web-before.png" \
      type input.vcl-edit ' 2' wait .vcl-statusbar Modified \
      click text=Save wait .vcl-statusbar Saved shot "$state/web-after.png"
    "$0" stop
    "$0" desktop platform/desktop/examples/app || echo "desktop: exit $?"
    "$0" stop
    ;;
  stop)
    stop_pid "$state/web.pid"
    stop_pid "$state/desktop.pid"
    echo stopped
    ;;
  *)
    sed -n "2,18p" "$0"
    exit 2
    ;;
esac

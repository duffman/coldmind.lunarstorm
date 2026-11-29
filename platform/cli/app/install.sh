#!/bin/sh
# Builds and installs the CLI and desktop development/release tools on PATH.
#
#   platform/cli/app/install.sh
#   LUNAR_FEATURES=runtime platform/cli/app/install.sh  # runtime-only CLI
#   LUNAR_BIN_DIR=/usr/local/bin platform/cli/app/install.sh
#
# Binaries are copied to <repo>/_build and to $LUNAR_BIN_DIR (default
# ~/.local/bin). If that directory is not on PATH, a line adding it is appended
# to ~/.zshrc.
set -eu

root=$(cd "$(dirname "$0")/../../.." && pwd)
features=${LUNAR_FEATURES:-runtime,build,frontend,project}
bin_dir=${LUNAR_BIN_DIR:-$HOME/.local/bin}

cd "$root"
cargo build --locked --profile platform -p lunarstorm --bin lunar --no-default-features --features "$features"
binaries="lunar"
case ",$features," in
  *,build,*)
    cargo build --locked --profile platform -p lunarstorm-platform --bin lunarstorm-debug
    cargo build --locked --profile platform -p lunarstorm-platform --no-default-features --bin lunarstorm-release
    cargo build --locked --profile platform -p lunarstorm-pack --bin lunarstorm-pack
    binaries="$binaries lunarstorm-debug lunarstorm-release lunarstorm-pack"
    ;;
esac

target=$(cargo metadata --format-version 1 --no-deps | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')
mkdir -p "$root/_build" "$bin_dir"
for binary in $binaries; do
  cp "$target/platform/$binary" "$root/_build/$binary"
  cp "$target/platform/$binary" "$bin_dir/$binary"
done

case ":$PATH:" in
  *":$bin_dir:"*) ;;
  *)
    echo "export PATH=\"$bin_dir:\$PATH\"" >> "$HOME/.zshrc"
    echo "added $bin_dir to PATH in ~/.zshrc; open a new shell"
    ;;
esac

echo "installed $bin_dir/lunar ($("$bin_dir/lunar" --version))"
echo "tools: $binaries"

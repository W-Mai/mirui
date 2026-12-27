#!/bin/sh
set -eu

web_dir=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
repo_root=$(CDPATH= cd -- "$web_dir/../.." && pwd)
output_parent="$repo_root/target/gallery-site"
output_dir="$output_parent/tui-terminal"
stamp="$output_parent/tui-terminal.stamp"

if [ -f "$stamp" ] && [ -s "$output_dir/tui-terminal.js" ] && [ -s "$output_dir/tui-terminal.css" ]; then
    if ! find \
        "$web_dir/tui-terminal" \
        "$web_dir/build-tui-terminal.sh" \
        "$repo_root/docs/package.json" \
        "$repo_root/docs/bun.lock" \
        -type f -newer "$stamp" -print -quit | grep -q .; then
        exit 0
    fi
fi

mkdir -p "$output_dir"

bun_bin=""
if bun --version >/dev/null 2>&1; then
    bun_bin="bun"
elif command -v mise >/dev/null 2>&1; then
    bun_bin="mise exec bun@latest -- bun"
else
    echo "error: bun is required to bundle gallery/web/tui-terminal" >&2
    exit 1
fi

if [ ! -d "$repo_root/docs/node_modules/@xterm/xterm" ]; then
    (cd "$repo_root/docs" && $bun_bin install --frozen-lockfile)
fi

NODE_PATH="$repo_root/docs/node_modules" \
    $bun_bin build "$web_dir/tui-terminal/entry.js" \
    --outfile "$output_dir/tui-terminal.js" \
    --format=esm \
    --minify \
    --target=browser

{
    cat "$repo_root/docs/node_modules/@xterm/xterm/css/xterm.css"
    printf '\n'
    cat "$web_dir/tui-terminal/style.css"
} > "$output_dir/tui-terminal.css"

touch "$stamp"

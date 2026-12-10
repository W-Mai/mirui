#!/bin/sh
set -eu

web_dir=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
repo_root=$(CDPATH= cd -- "$web_dir/../.." && pwd)
output_parent="$repo_root/target/gallery-site"
output_dir="$output_parent/live-studio"
stamp="$output_parent/live-studio.stamp"

if [ -f "$stamp" ] && [ -s "$output_dir/live-studio.js" ] && [ -s "$output_dir/live-studio.css" ]; then
    if ! find \
        "$web_dir/live-studio" \
        "$web_dir/build-live-studio.sh" \
        "$repo_root/docs/.vitepress/theme/mirvm-cm.js" \
        "$repo_root/docs/.vitepress/theme/mirvm-editor.js" \
        "$repo_root/docs/.vitepress/theme/mirvm-color.js" \
        "$repo_root/docs/examples/mirvm-playground/src/presets" \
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
    echo "error: bun is required to bundle gallery/web/live-studio" >&2
    exit 1
fi

if [ ! -d "$repo_root/docs/node_modules/@codemirror" ]; then
    (cd "$repo_root/docs" && $bun_bin install --frozen-lockfile)
fi

# Run bun build with NODE_PATH pointing to docs/node_modules so @codemirror/* resolves cleanly.
NODE_PATH="$repo_root/docs/node_modules" \
    $bun_bin build "$web_dir/live-studio/entry.js" \
    --outfile "$output_dir/live-studio.js" \
    --format=esm \
    --minify \
    --target=browser \
    --loader .rs:text \
    --loader .toml:text

cp "$web_dir/live-studio/style.css" "$output_dir/live-studio.css"
touch "$stamp"

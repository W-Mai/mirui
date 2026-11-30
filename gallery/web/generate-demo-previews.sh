#!/bin/sh
set -eu

web_dir=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
repo_root=$(CDPATH= cd -- "$web_dir/../.." && pwd)
output_parent="$repo_root/target/gallery-site"
output_dir="$output_parent/demo-previews"
stamp="$output_parent/demo-previews.stamp"

if [ -f "$stamp" ] && [ -d "$output_dir" ]; then
    if ! find \
        "$repo_root/src" \
        "$repo_root/gallery/src" \
        "$repo_root/gallery/pixel-flight" \
        "$repo_root/gallery/flux-run" \
        "$repo_root/gallery/continuum" \
        "$repo_root/extensions/sprite-stack" \
        "$repo_root/gallery/examples/tools" \
        "$repo_root/Cargo.toml" \
        "$repo_root/Cargo.lock" \
        "$repo_root/gallery/Cargo.toml" \
        "$web_dir/generate-demo-previews.sh" \
        -type f -newer "$stamp" -print -quit | grep -q .; then
        exit 0
    fi
fi

mkdir -p "$output_parent"
temporary_dir=$(mktemp -d "$output_parent/.demo-previews.XXXXXX")
trap 'rm -rf "$temporary_dir"' EXIT HUP INT TERM

cargo run \
    --quiet \
    --manifest-path "$repo_root/Cargo.toml" \
    --package gallery \
    --no-default-features \
    --features snapshot \
    --example demo_previews_snapshot \
    --release \
    -- --site "$temporary_dir"

rm -rf "$output_dir"
mv "$temporary_dir" "$output_dir"
touch "$stamp"

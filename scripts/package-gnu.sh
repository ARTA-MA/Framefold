#!/usr/bin/env bash
set -euo pipefail
target="${1:-x86_64-pc-windows-gnu}"
case "$target" in
  x86_64-pc-windows-gnu) loader_arch=x64; filename=Framefold.exe ;;
  i686-pc-windows-gnu) loader_arch=x86; filename=Framefold-x86.exe ;;
  *) echo "Choose x86_64-pc-windows-gnu or i686-pc-windows-gnu." >&2; exit 2 ;;
esac
cargo build --locked --release --target "$target" --bin framefold
build_dir="$(cargo metadata --format-version=1 --no-deps | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')"
loader_root="$(cargo metadata --locked --format-version=1 --filter-platform "$target" | python3 -c 'import json,sys,pathlib; print(next(pathlib.Path(p["manifest_path"]).parent for p in json.load(sys.stdin)["packages"] if p["name"]=="webview2-com-sys"))')"
export FRAMEFOLD_GUI="$build_dir/$target/release/framefold.exe"
export FRAMEFOLD_LOADER="$loader_root/$loader_arch/WebView2Loader.dll"
cargo build --locked --release --target "$target" --features portable --bin framefold-portable
mkdir -p dist
cp "$build_dir/$target/release/framefold-portable.exe" "dist/$filename"

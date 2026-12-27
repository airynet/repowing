#!/bin/bash
set -euo pipefail
if [[ "$(uname -s)" != Darwin ]]; then echo "此脚本适用于 macOS，Windows 请使用 run.ps1。" >&2; exit 1; fi
if [[ $# -gt 1 ]]; then echo "用法  ./run.sh [仓库路径]" >&2; exit 2; fi
if [[ $# -eq 1 ]]; then
    repository="$(cd -- "$1" && pwd -P)"
    set -- "$repository"
fi
cd -- "$(dirname -- "$0")"
command -v cargo >/dev/null || { echo '请先安装 Rust 和 rustup。' >&2; exit 1; }
export MACOSX_DEPLOYMENT_TARGET=12.0
exec cargo run --locked -p repowing-ui --bin repowing-desktop -- "$@"

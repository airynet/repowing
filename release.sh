#!/bin/bash
set -euo pipefail
if [[ "$(uname -s)" != Darwin ]]; then echo "macOS 发布需要在 Mac 上执行。Windows 请使用 release.ps1。" >&2; exit 1; fi
if ! command -v python3 >/dev/null; then echo '请安装 Python 3.9 或更新版本，或运行 xcode-select --install。' >&2; exit 1; fi
root="$(cd -- "$(dirname -- "$0")" && pwd -P)"
exec python3 -B "$root/src/repowing-ui/macos/release.py" "$@"

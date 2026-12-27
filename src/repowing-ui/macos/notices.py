"""Collect the licenses of the normal Cargo dependencies for the shipped slices."""
import hashlib
import json
import re
import subprocess
from collections import defaultdict
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
LICENSE = re.compile(r"^(licen[cs]e|unlicense|copying|copyright|notice)([-._]|$)", re.I)
HAYRO = {
    "hayro-font": "assets/LICENSE_FOXIT",
    "hayro-cmap": "assets/LICENSE.txt",
    "hayro-interpret": "assets/CGATS_LICENSE.txt",
    "hayro-jpeg2000": "assets/LICENSE.txt",
}


def dependencies(target):
    tree = subprocess.check_output([
        "cargo", "tree", "--locked", "-p", "repowing-ui", "--target", target,
        "--edges", "normal", "--prefix", "none", "--format", "{p}"
    ], text=True, cwd=ROOT)
    keys = set()
    for row in tree.splitlines():
        name, version, *_ = row.split()
        if not name.startswith("repowing-"):
            keys.add((name, version.removeprefix("v")))
    if not any(k[0] == "gpui-kit" for k in keys):
        raise ValueError("缺少 GPUI Kit 运行时依赖")
    metadata = json.loads(subprocess.check_output([
        "cargo", "metadata", "--locked", "--format-version", "1", "--filter-platform", target
    ], cwd=ROOT))
    for package in metadata["packages"]:
        key = package["name"], package["version"]
        if key in keys:
            keys.remove(key)
            yield key, package
    if keys:
        raise ValueError(f"缺少依赖信息 {keys}")


def generate(targets, dest):
    packages = {}
    for target in targets:
        packages.update(dependencies(target))
    directories = {key: Path(p["manifest_path"]).parent for key, p in packages.items()}
    apache = directories["gpui-component", "1.0.0"] / "LICENSE-APACHE"
    headers = json.loads((HERE / "license-headers.json").read_text(encoding="utf-8"))
    mit = (HERE / "MIT.txt").read_text(encoding="utf-8")
    sections = defaultdict(list)
    lines = ["repowing - Third-party notices", ", ".join(targets),
             "Unmodified sources: https://crates.io/crates/<name>/<version>",
             "MPL-2.0 source: https://crates.io/api/v1/crates/option-ext/0.2.0/download", ""]
    for key, pkg in sorted(packages.items()):
        name, version = key
        label = f"{name} {version}"
        license_id = pkg["license"]
        if not license_id:
            raise ValueError(f"缺少许可证元数据 {label}")
        lines.append(f"{label}  {license_id}")
        folder = directories[key]
        files = sorted(f for f in folder.iterdir() if f.is_file() and LICENSE.match(f.name))
        if name in HAYRO:
            files.append(folder / HAYRO[name])
        if key == ("alloc-stdlib", "0.2.4"):
            shared = directories["alloc-no-stdlib", "2.0.4"] / "LICENSE"
            if hashlib.sha256(shared.read_bytes()).hexdigest() != "c0c56f26d9c051cac4d200c34c84e7ae9aaa853e01a982a1df08b09931e518ae":
                raise ValueError(f"请重新核对 {label} 的许可")
            files.append(shared)
        if name in ("rust-i18n-macro", "rust-i18n-support"):
            files.append(directories["rust-i18n", version] / "LICENSE")
        if "Apache-2.0" in license_id and (not files or name == "gpui-kit-assets"):
            files.append(apache)
        if not files and license_id == "MIT":
            pinned = headers.get(f"{name}-{version}")
            if pinned:
                url, header = pinned
                lines.append(f"  {url}")
                lines.append(header)
            elif pkg["repository"] == "https://github.com/madsmtm/objc2":
                lines.append("  Copyright (c) Steven Sheldon")
                lines.append("  objc2 contributors, including Mads Marquart")
            elif name in {"seahash", "tree-sitter-diff"}:
                lines.append("  Authors per Cargo.toml: " + ", ".join(pkg["authors"]))
            else:
                raise ValueError(f"请补充 MIT 版权信息 {label}")
            sections[mit.strip()].append(label + " / MIT")
        elif not any(re.match(r"^(licen[cs]e|unlicense|copying)", f.name, re.I) for f in files):
            raise ValueError(f"缺少许可证文件 {label}")
        for path in files:
            body = path.read_text(encoding="utf-8-sig").strip()
            if not body:
                raise ValueError(f"许可证为空 {path}")
            sections[body].append(f"{label} / {path.name}")
    for body, owners in sections.items():
        lines.extend(["", "=" * 72, *owners, "", body])
    dest.write_text("\n".join(lines) + "\n", encoding="utf-8")
    return len(packages)

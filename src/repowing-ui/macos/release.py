"""Build, sign and verify self-contained macOS distributions."""
import argparse
import datetime
import hashlib
import json
import os
from pathlib import Path
import plistlib
import re
import shutil
import subprocess
import sys
import tempfile

import notices

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
MINIMUM = "12.0"
BINARY = "repowing-desktop"
NOTICES = "THIRD-PARTY-NOTICES.txt"
TARGET = {"intel": "x86_64-apple-darwin", "arm64": "aarch64-apple-darwin"}
SLICES = {"intel": ["x86_64"], "arm64": ["arm64"], "universal": ["x86_64", "arm64"]}
MODES = ["intel", "arm64", "both", "universal"]


def run(*args, output=False, **kwargs):
    result = subprocess.run(args, cwd=ROOT, check=True,
                            stdout=subprocess.PIPE if output else None, **kwargs)
    if output:
        return result.stdout.decode().strip()


def require(ok, message):
    if not ok:
        raise ValueError(message)


def digest(path):
    sha = hashlib.sha256()
    with path.open("rb") as file:
        for part in iter(lambda: file.read(1024 * 1024), b""):
            sha.update(part)
    return sha.hexdigest()


def architectures(path):
    return sorted(run("lipo", "-archs", path, output=True).split())


def preflight(arches, args):
    require(sys.version_info >= (3, 9), "需要 Python 3.9 或更新版本")
    for tool in ["rustup", "cargo", "rustc", "git"]:
        require(shutil.which(tool), f"请安装 {tool} 并将它加入 PATH")
    for tool in ["xcrun", "clang", "lipo", "ditto", "hdiutil", "codesign", "otool"]:
        require(shutil.which(tool), f"缺少 {tool}，请执行 xcode-select --install 并检查开发者目录")
    toolchain = run("rustup", "show", "active-toolchain", output=True).split()[0]
    installed = run("rustup", "target", "list", "--toolchain", toolchain,
                    "--installed", output=True).split()
    missing = [TARGET[a] for a in arches if TARGET[a] not in installed]
    require(not missing, f"工具链 {toolchain} 缺少交叉编译目标，请下载后重试\n"
            f"rustup target add {' '.join(missing)} --toolchain {toolchain}")
    try:
        sdk = run("xcrun", "--sdk", "macosx", "--show-sdk-path", output=True)
        print(f"Rust {toolchain}   SDK {sdk}   macOS {MINIMUM}+")
        # Probe actual cross-linking, including a framework used by the app.
        with tempfile.TemporaryDirectory() as temp:
            for arch in arches:
                cpu = SLICES[arch][0]
                dest = Path(temp) / "probe"
                run("xcrun", "--sdk", "macosx", "clang", "-arch", cpu, "-isysroot", sdk,
                    "-mmacosx-version-min=" + MINIMUM, "-x", "objective-c", "-",
                    "-framework", "AppKit", "-o", dest,
                    input=b"#import <AppKit/AppKit.h>\nint main(void) {return 0;}\n")
                require(architectures(dest) == [cpu], f"工具链无法交叉编译 {cpu}")
    except subprocess.CalledProcessError as e:
        raise ValueError("请运行 xcode-select --install 或安装支持所选架构的 Xcode 和 macOS SDK") from e
    require(not args.notary_profile or args.identity,
            "公证需要 --identity 指定 Developer ID Application 签名身份")
    if args.identity:
        identities = run("security", "find-identity", "-v", "-p", "codesigning", output=True)
        matches = re.findall(r'\b([0-9A-F]{40}) "([^"]+)"', identities)
        candidates = [key for key, name in matches if name.startswith("Developer ID Application:")
                      and args.identity in (key, name)]
        require(len(candidates) == 1, "未找到唯一有效的 Developer ID Application 证书，请检查登录钥匙串")
        args.identity = candidates[0]
    if args.notary_profile:
        for tool in ["notarytool", "stapler"]:
            try:
                run("xcrun", "--find", tool, output=True)
            except subprocess.CalledProcessError as e:
                raise ValueError(f"缺少 {tool}，请安装或更新 Xcode 开发工具") from e


def build(arches, stamp):
    env = dict(os.environ, MACOSX_DEPLOYMENT_TARGET=MINIMUM, REPOWING_BUILD_STAMP=stamp)
    cmd = ["cargo", "build", "--release", "--locked", "-p", "repowing-ui",
           "--bin", BINARY, "--message-format=json-render-diagnostics"]
    for arch in arches:
        cmd.extend(["--target", TARGET[arch]])
    results = {}
    for row in run(*cmd, output=True, env=env).splitlines():
        msg = json.loads(row)
        if msg["reason"] == "compiler-artifact" and msg["target"]["name"] == BINARY and msg.get("executable"):
            path = Path(msg["executable"])
            for arch in arches:
                if architectures(path) == SLICES[arch]:
                    results[arch] = path
    require(set(results) == set(arches), "Cargo 未返回所有目标架构的可执行文件")
    return results


def sign(path, identity):
    options = ["--timestamp"] if identity else ["--timestamp=none"]
    if identity and path.suffix == ".app":
        options.extend(["--options", "runtime"])
    run("codesign", "--force", "--sign", identity or "-", *options, path)
    run("codesign", "--verify", "--strict", "--all-architectures", path)


def notarize(upload, staple, profile):
    result = json.loads(run("xcrun", "notarytool", "submit", upload, "--keychain-profile",
                            profile, "--wait", "--output-format", "json", output=True))
    require(result.get("status") == "Accepted",
            f"Apple 未通过公证，状态 {result.get('status')}，请求 ID {result.get('id')}")
    run("xcrun", "stapler", "staple", staple)
    run("xcrun", "stapler", "validate", staple)


def archive(app, dest):
    run("ditto", "-c", "-k", "--sequesterRsrc", "--keepParent", app, dest)


def package(directory, mode, binaries, version, stamp, args):
    directory.mkdir()
    selected = list(TARGET) if mode == "universal" else [mode]
    targets = [TARGET[k] for k in selected]
    app = directory / "repowing.app"
    contents = app / "Contents"
    resources = contents / "Resources"
    exe = contents / "MacOS" / BINARY
    resources.mkdir(parents=True)
    exe.parent.mkdir()
    if mode == "universal":
        run("lipo", "-create", *[binaries[k] for k in selected], "-output", exe)
    else:
        shutil.copy2(binaries[mode], exe)
    exe.chmod(0o755)
    with (HERE / "Info.plist").open("rb") as fp:
        info = plistlib.load(fp)
    info["CFBundleVersion"] = f"{int(stamp[:4])}.{int(stamp[4:6])}.{int(stamp[6:])}"
    info["RepowingVersion"] = version
    (contents / "Info.plist").write_bytes(plistlib.dumps(info))
    shutil.copy2(HERE / "repowing.icns", resources)
    count = notices.generate(targets, directory / NOTICES)
    shutil.copy2(directory / NOTICES, resources)
    verify_linkage(exe, SLICES[mode])
    sign(app, args.identity)
    stem = f"repowing_{version}_{mode}"
    zip_path = directory / (stem + ".zip")
    dmg = directory / (stem + ".dmg")
    with tempfile.TemporaryDirectory(dir=directory) as temp:
        stage = Path(temp)
        if args.notary_profile:
            submission = stage / "submission.zip"
            archive(app, submission)
            notarize(submission, app, args.notary_profile)
            submission.unlink()
        archive(app, zip_path)
        run("ditto", app, stage / app.name)
        (stage / "Applications").symlink_to("/Applications")
        run("hdiutil", "create", "-quiet", "-volname", "repowing", "-format", "UDZO",
            "-fs", "HFS+", "-srcfolder", stage, dmg)
    if args.identity:
        sign(dmg, args.identity)
    if args.notary_profile:
        notarize(dmg, dmg, args.notary_profile)
    manifest = {
        "version": version, "ui": "gpui-kit", "mode": mode, "targets": targets,
        "buildTime": args.time.isoformat(), "minimumSystemVersion": MINIMUM,
        "signature": "Developer ID" if args.identity else "ad-hoc",
        "notarized": bool(args.notary_profile), "packages": count,
        "files": [{"name": str(p.relative_to(directory)), "sha256": digest(p)}
                  for p in [exe, directory / NOTICES, zip_path, dmg]],
    }
    (directory / "release.json").write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
    verify(directory)


def verify_linkage(exe, slices):
    for arch in slices:
        commands = run("otool", "-arch", arch, "-l", exe, output=True)
        minimum = re.search(r"^\s*minos\s+(\S+)", commands, re.M)
        require(minimum and minimum.group(1) == MINIMUM,
                f"{arch} 的最低系统版本不匹配，应为 macOS {MINIMUM}")
        dylibs = run("otool", "-arch", arch, "-L", exe, output=True)
        for entry in dylibs.splitlines()[1:]:
            require(entry.strip().startswith(("/usr/lib/", "/System/Library/")),
                    f"{arch} 依赖未打包的动态库 {entry.strip()}")


def verify_app(app, expected, exe_hash, manifest):
    exe = app / "Contents" / "MacOS" / BINARY
    require(exe.is_file() and os.access(exe, os.X_OK), f"主程序不存在或不可执行 {exe}")
    require(digest(exe) == exe_hash and architectures(exe) == expected, f"程序架构或校验值不匹配 {app}")
    info = plistlib.loads((app / "Contents/Info.plist").read_bytes())
    require(info["CFBundleIdentifier"] == "app.repowing.desktop"
            and info["CFBundleExecutable"] == BINARY
            and info["LSMinimumSystemVersion"] == MINIMUM
            and info["RepowingVersion"] == manifest["version"], "应用信息不匹配")
    run("codesign", "--verify", "--deep", "--strict", "--all-architectures", app)
    if manifest["signature"] == "Developer ID":
        run("codesign", "--verify", "-R=anchor apple generic and certificate leaf[field.1.2.840.113635.100.6.1.13] exists", app)
    if manifest["notarized"]:
        run("xcrun", "stapler", "validate", app)


def verify(directory):
    manifest = json.loads((directory / "release.json").read_text())
    expected = sorted(SLICES[manifest["mode"]])
    files = {i["name"]: i["sha256"] for i in manifest["files"]}
    stem = "repowing_{}_{}".format(manifest["version"], manifest["mode"])
    exe_name = f"repowing.app/Contents/MacOS/{BINARY}"
    require(manifest["signature"] in ("ad-hoc", "Developer ID") and
            (not manifest["notarized"] or manifest["signature"] == "Developer ID") and
            manifest["minimumSystemVersion"] == MINIMUM and
            re.fullmatch(r"1\.0\.0\.\d{8}", manifest["version"]) and
            set(files) == {exe_name, NOTICES, stem + ".zip", stem + ".dmg"}, "发布清单无效")
    for name, checksum in files.items():
        require(digest(directory / name) == checksum, f"SHA256 不匹配 {name}")
    app = directory / "repowing.app"
    verify_app(app, expected, files[exe_name], manifest)
    verify_linkage(directory / exe_name, expected)
    require(digest(app / "Contents/Resources" / NOTICES) == files[NOTICES], "应用内许可文件不匹配")
    dmg = directory / (stem + ".dmg")
    run("hdiutil", "verify", "-quiet", dmg)
    if manifest["signature"] == "Developer ID":
        run("codesign", "--verify", "--strict", dmg)
    if manifest["notarized"]:
        run("xcrun", "stapler", "validate", dmg)
    with tempfile.TemporaryDirectory() as temp:
        root = Path(temp)
        run("ditto", "-x", "-k", directory / (stem + ".zip"), root)
        verify_app(root / "repowing.app", expected, files[exe_name], manifest)
        mount = root / "mount"
        mount.mkdir()
        run("hdiutil", "attach", "-quiet", "-nobrowse", "-readonly", "-mountpoint", mount, dmg)
        try:
            verify_app(mount / "repowing.app", expected, files[exe_name], manifest)
            require(os.readlink(mount / "Applications") == "/Applications", "DMG 缺少应用程序目录快捷方式")
        finally:
            run("hdiutil", "detach", "-quiet", mount)
    print(f"已验证 {stem}   {', '.join(expected)}   {manifest['signature']}   APP / ZIP / DMG")


def main():
    parser = argparse.ArgumentParser(description="repowing macOS 打包及验证")
    parser.add_argument("--arch", choices=MODES)
    parser.add_argument("--output-root", type=Path, default=ROOT / "release/macos")
    parser.add_argument("--dry-run", action="store_true", help="只检查开发环境和目标架构")
    parser.add_argument("--verify", type=Path, help="验证版本目录或单个架构目录")
    parser.add_argument("--identity", help="Developer ID Application 证书全名或指纹")
    parser.add_argument("--notary-profile", help="notarytool 钥匙串配置名，启用提交和装订")
    args = parser.parse_args()
    if args.verify:
        root = args.verify.resolve()
        if (root / "release.json").is_file():
            verify(root)
        else:
            found = [root / mode for mode in SLICES if (root / mode).is_dir()]
            require(found, "没有找到可验证的 release.json")
            for directory in found:
                verify(directory)
        return
    if not args.arch and sys.stdin.isatty() and not args.dry_run:
        print("1. Intel\n2. Apple Silicon\n3. 两种架构分别打包\n4. Universal 通用版")
        choice = input("请选择发布方式 [4] ").strip() or "4"
        require(choice in ("1", "2", "3", "4"), "请选择 1 至 4")
        args.arch = MODES[int(choice)-1]
    args.arch = args.arch or "universal"
    args.time = datetime.datetime.now().astimezone()
    stamp = args.time.strftime("%y%m%d%H")
    version = "1.0.0." + stamp
    root = args.output_root.resolve() / version
    arches = list(TARGET) if args.arch in ("both", "universal") else [args.arch]
    modes = arches if args.arch == "both" else [args.arch]
    preflight(arches, args)
    print(f"repowing {version}   {args.arch}   {root}", flush=True)
    if args.dry_run:
        return
    for mode in modes:
        require(not (root / mode).exists(), f"{root / mode} 已存在，请指定不同的 --output-root")
    binaries = build(arches, stamp)
    root.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix=".staging-", dir=root) as temp:
        for mode in modes:
            package(Path(temp) / mode, mode, binaries, version, stamp, args)
        for mode in modes:
            dest = root / mode
            (Path(temp) / mode).rename(dest)
            print(f"发布完成 {dest}")


if __name__ == "__main__":
    try:
        main()
    except (ValueError, KeyError, OSError, subprocess.CalledProcessError, EOFError) as error:
        sys.exit(f"发布失败  {error}")

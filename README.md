# repowing

repowing 是一款使用 Rust 和 GPUI Kit 构建的中文桌面 Git 客户端。你可以在同一窗口浏览分支历史、比较提交、按变更块暂存代码并处理合并冲突。

## 在 Windows 上使用

安装 [Git for Windows](https://gitforwindows.org/) 后，运行发布包中以 `-setup.exe` 结尾的安装程序，或直接启动独立版。打开 repowing 即可选择本地仓库、初始化新仓库或克隆远程仓库。

## 在 macOS 上使用

支持 macOS 12 及以上。Intel Mac 选择 `intel`，Apple 芯片 Mac 选择 `arm64`，`universal` 通用包可在两种机器上运行。打开 DMG 后把 `repowing.app` 拖入「应用程序」，或解压 ZIP。公开分发请使用已由 Developer ID 签名并通过公证的包。

- 在系统菜单栏中访问「文件」「编辑」「视图」「仓库」「窗口」和「帮助」。按 ⌘, 打开设置，⌘O 打开仓库，⌘P 快速打开文件，⌘R 刷新，⌘S 保存，⌘F 查找，⌥⌘F 替换，⌘回车提交。可在设置中更改工作台快捷键。
- 红色关闭按钮和 ⌘W 关闭窗口，点 Dock 图标可重新打开。⌘Q 退出应用。未保存的内容、运行中的命令和正在进行的操作会触发相应的确认或拦截。
- 在「视图」中打开命令行。首选系统 Zsh，缺少时使用 Bash。⌘C 复制选区，⌃C 中断命令。内置终端使用独立提示符，不加载用户的 shell 启动文件。
- 支持 Finder 定位、移入废纸篓、选择 `.app` 或可执行文件作为编辑器。HTTP 凭据保存在钥匙串中。Git 和环境变量的显式代理配置优先，未指定时使用 macOS 系统设置，包括自动代理脚本。
- 使用 GitHub 的 HTTPS 地址时，若已保存的凭据被拒，或更新应用后读取旧凭据需要钥匙串确认，repowing 会保留原记录，依次尝试 Git 凭据助手和该仓库的 GitHub 授权。已有授权可用时不会重复打开浏览器。授权缺失或失效时，按状态栏提示在浏览器中登录。可在「仓库 → 远程库管理 → GitHub 授权」安装 Git Credential Manager 或重新登录。
- 未找到 Git 时可运行 `xcode-select --install`，或在「设置 → Git」中选择 Git 可执行文件。自动查找会检查 PATH、Homebrew 常用目录和系统 Git。

## Windows 开发

安装 [rustup](https://rustup.rs/)、Visual Studio 的「使用 C++ 的桌面开发」工作负载和 Windows SDK。在项目根目录用 PowerShell 执行以下命令。

```powershell
.\run.ps1                       # 启动应用
cargo test --locked --workspace  # 运行测试
.\release.ps1                   # 打包独立版和安装程序，需 NSIS 3
```

## macOS 开发和发布

在 Mac 上准备 Xcode 命令行工具、Git、rustup 和 Python 3.9 或更高版本。在项目根目录执行，Rust 版本由 `rust-toolchain.toml` 指定。

```bash
xcode-select --install                 # 已安装开发工具时跳过
./run.sh                               # 也可指定仓库，如 ./run.sh "/路径/我的仓库"
MACOSX_DEPLOYMENT_TARGET=12.0 cargo test --locked --workspace
python3 -B src/repowing-ui/macos/test_release.py
./release.sh --dry-run --arch universal
```

脚本会检查当前 Rust 工具链和所选架构，并实际试链接 macOS SDK。缺少编译目标时按报错中的命令安装。在 Intel Mac 上交叉编译 Apple 芯片版需要 `rustup target add aarch64-apple-darwin`，在 Apple 芯片 Mac 上交叉编译 Intel 版需要 `rustup target add x86_64-apple-darwin`。

| 发布命令 | 产物 |
| --- | --- |
| `./release.sh --arch intel` | x86_64 单架构包 |
| `./release.sh --arch arm64` | arm64 单架构包 |
| `./release.sh --arch both` | 两份独立的单架构包 |
| `./release.sh --arch universal` | 同时包含 x86_64 和 arm64 的通用包 |

直接运行 `./release.sh` 可交互选择，非交互环境默认生成通用包。每个 `release/macos/1.0.0.YYMMDDHH/<架构>/` 目录包含应用、ZIP、DMG、第三方许可和带 SHA-256 的 `release.json`。脚本先完成签名、架构和最低系统版本检查，再解压 ZIP、只读挂载 DMG 校验内容。相同版本和架构不会覆盖，重复构建可用 `--output-root` 指定新目录。

```bash
./release.sh --verify "release/macos/<版本号>"  # 也可传入单个架构目录
```

默认使用本地临时签名，适合本机测试。正式发布需准备有效的 Developer ID Application 证书。在钥匙串中用 `notarytool` 保存公证凭据，避免把密码写入脚本或仓库。传入 `--notary-profile` 后，脚本会向 Apple 提交应用和 DMG，等待审核通过并装订公证票据。只传入 `--identity` 时只做签名。

```bash
security find-identity -v -p codesigning
xcrun notarytool store-credentials repowing-notary
./release.sh --arch universal \
  --identity "Developer ID Application: 证书名称 (团队 ID)" \
  --notary-profile repowing-notary
```

以下测试会启动临时应用、将一个测试文件移入废纸篓，或在钥匙串中短暂创建测试凭据。凭据测试只连接本机的临时 Git HTTP 服务。

```bash
cargo test --locked -p repowing-core --test macos -- --include-ignored
cargo run --locked -p repowing-ui --example macos_keychain_check
```

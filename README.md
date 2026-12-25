# repowing

repowing 是一款使用 Rust 和 GPUI Kit 构建的中文桌面 Git 客户端。你可以在同一窗口浏览分支历史、比较提交、按变更块暂存代码并处理合并冲突。

## 在 Windows 上使用

安装 [Git for Windows](https://gitforwindows.org/) 后，运行发布包中以 `-setup.exe` 结尾的安装程序，或直接启动独立版。打开 repowing 即可选择本地仓库、初始化新仓库或克隆远程仓库。

## 开发

安装 [rustup](https://rustup.rs/)、Visual Studio 的「使用 C++ 的桌面开发」工作负载和 Windows SDK。在项目根目录用 PowerShell 执行以下命令。

```powershell
.\run.ps1                       # 启动应用
cargo test --locked --workspace  # 运行测试
.\release.ps1                   # 打包独立版和安装程序，需 NSIS 3
```

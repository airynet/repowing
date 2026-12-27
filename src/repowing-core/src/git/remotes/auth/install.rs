//! Optional, user-initiated Git Credential Manager installation. The app does
//! not run the system installer or register a global Git credential helper.
use super::*;
use sha2::{Digest, Sha256};

const VERSION: &str = "3.0.2";
const EXE: &str = "git-credential-manager";

// Pin both archives from the same GitHub release. Select native ARM64 even
// when the user runs the Intel build of repowing under Rosetta.
fn archive() -> (&'static str, &'static str) {
    if cfg!(target_arch = "aarch64")
        || Command::new("/usr/sbin/sysctl")
            .args(["-n", "hw.optional.arm64"])
            .output()
            .is_ok_and(|o| o.status.success() && string(&o) == "1")
    {
        (
            "arm64",
            "2031e8f81683ff0bd835a762e6cfd0831e9d28cdd5a55b10135c73e9498750cc",
        )
    } else {
        (
            "x64",
            "a59672ed02fd5e785a4ff89a70890955a958015867995c1079023d3fbc6643b1",
        )
    }
}

pub(super) fn manager(task: &GitTask) -> AppResult<PathBuf> {
    let dest = macos::private_dir().ok_or_else(|| AppError::new("无法定位用户主目录", ""))?;
    download(&dest, task)
}

fn download(dest: &Path, task: &GitTask) -> AppResult<PathBuf> {
    let base = dest.parent().unwrap();
    fs::create_dir_all(base)?;
    let stage = tempfile::tempdir_in(base)?;
    let file = stage.path().join("gcm.tar.gz");
    let (arch, digest) = archive();
    let url = format!("https://github.com/git-ecosystem/git-credential-manager/releases/download/v{VERSION}/gcm-osx-{arch}-{VERSION}.tar.gz");
    task.send("正在下载 Git Credential Manager…".into());
    let mut curl = Command::new("/usr/bin/curl");
    crate::network_proxy::configure(&mut curl, &url);
    curl.args([
        "-q",
        "--fail",
        "--silent",
        "--show-error",
        "--location",
        "--proto",
        "=https",
        "--proto-redir",
        "=https",
        "--retry",
        "2",
        "--retry-all-errors",
        "--connect-timeout",
        "15",
        "--max-time",
        "180",
        "--output",
    ])
    .arg(&file)
    .arg(url);
    checked(
        tasks::run_with_timeout(
            &mut curl,
            Some(task),
            &|v| v.to_vec(),
            Duration::from_secs(300),
        )?,
        "下载 Git Credential Manager 失败，请检查网络或代理",
    )?;
    verify_and_install(&file, digest, dest, task)
}

fn verify_and_install(
    file: &Path,
    digest: &str,
    dest: &Path,
    task: &GitTask,
) -> AppResult<PathBuf> {
    let mut hash = Sha256::new();
    std::io::copy(&mut fs::File::open(file)?, &mut hash)?;
    if format!("{:x}", hash.finalize()) != digest {
        return Err(AppError::new(
            "Git Credential Manager 下载校验失败",
            "未安装，请重新下载",
        ));
    }
    let unpacked = file.parent().unwrap().join("files");
    fs::create_dir(&unpacked)?;
    let run = |cmd: &mut Command, message: &str| {
        checked(tasks::run(cmd, Some(task), |v| v.to_vec())?, message)
    };
    run(
        Command::new("/usr/bin/tar")
            .arg("-xzf")
            .arg(file)
            .arg("-C")
            .arg(&unpacked),
        "无法解压 Git Credential Manager",
    )?;
    run(
        Command::new("/usr/bin/codesign")
            .args([
                "--verify",
                "--strict",
                r#"-R=anchor apple generic and certificate leaf[subject.OU] = "UBF8T346G9""#,
            ])
            .arg(unpacked.join(EXE)),
        "Git Credential Manager 的 Microsoft 签名验证失败",
    )?;
    if dest.symlink_metadata().is_ok() {
        return Err(AppError::new(
            "授权组件目录已存在，已保留原文件",
            display_path(dest),
        ));
    }
    fs::rename(unpacked, dest)?;
    Ok(dest.join(EXE))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "downloads the signed GCM release into an isolated temporary directory"]
    fn install_signed_manager_in_temp_directory() {
        let temp = tempfile::tempdir().unwrap();
        let dest = temp.path().join("授权 helper");
        let exe = download(&dest, &GitTask::default()).unwrap();
        let output = Command::new(exe).arg("--version").output().unwrap();
        assert!(output.status.success() && string(&output).starts_with(VERSION));
    }

    #[test]
    fn bad_download_is_rejected_before_extraction() {
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("download");
        let dest = temp.path().join("gcm");
        fs::write(&file, b"incomplete").unwrap();
        let error = verify_and_install(&file, archive().1, &dest, &GitTask::default()).unwrap_err();
        assert!(error.message.contains("校验失败"));
        assert!(!dest.exists() && !temp.path().join("files").exists());
    }
}

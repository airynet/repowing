#![cfg(target_os = "macos")]

use repowing_core::{git, settings};
use std::{fs, os::unix::fs::PermissionsExt, path::Path, process::Command};

#[test]
fn git_and_editor_paths_check_permissions_and_accept_bundles_only_for_editors() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Git 工具");
    fs::write(&path, "#!/bin/sh\nexec /usr/bin/git \"$@\"\n").unwrap();
    let name = path.to_str().unwrap();
    assert!(git::check_git_executable(name).is_err());
    assert!(!settings::valid_editor(&path));
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(settings::valid_editor(&path));
    assert!(git::check_git_executable(name)
        .unwrap()
        .starts_with("git version "));
    assert!(git::check_git_executable("")
        .unwrap()
        .starts_with("git version "));
    let app = dir.path().join("Editor.app");
    fs::create_dir(&app).unwrap();
    assert!(!settings::valid_editor(&app));
    assert!(settings::valid_editor(Path::new(
        "/System/Applications/TextEdit.app"
    )));
    assert!(git::check_git_executable("/System/Applications/TextEdit.app").is_err());
}

#[test]
#[ignore = "launches a disposable app and moves one synthetic file to the Trash"]
fn launch_services_and_trash_work_for_unicode_filenames() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let name = format!(
        "repowing 测试 {}.txt",
        root.file_name().unwrap().to_str().unwrap()
    );
    let file = root.join(&name);
    fs::write(&file, "repowing macOS test").unwrap();
    assert!(!git::file_applications(&root, &name).unwrap().is_empty());
    assert!(!git::extension_applications(".txt").unwrap().is_empty());
    // A disposable document handler records receipt of the open event without
    // touching the user's editor or changing the default application.
    let app = root.join("测试编辑器.app");
    let script = r#"on open inputFiles
set sourceFile to POSIX path of item 1 of inputFiles
set receipt to open for access POSIX file (sourceFile & ".received") with write permission
write sourceFile to receipt as «class utf8»
close access receipt
end open"#;
    assert!(Command::new("/usr/bin/osacompile")
        .arg("-o")
        .arg(&app)
        .args(["-e", script])
        .status()
        .unwrap()
        .success());
    settings::save(
        &root.join("settings.json"),
        settings::GitSettings {
            editor_path: app.to_str().unwrap().into(),
            ..Default::default()
        },
    )
    .unwrap();
    git::open_external_editor(&root, &name).unwrap();
    let receipt = root.join(format!("{name}.received"));
    for _ in 0..150 {
        if fs::read_to_string(&receipt).as_deref().ok() == file.to_str() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    assert_eq!(
        fs::read_to_string(&receipt).unwrap(),
        file.to_str().unwrap()
    );
    let preview = git::preview_recycle(&root, &name, false).unwrap();
    git::recycle_confirmed(&root, preview).unwrap();
    assert!(!file.exists());
    assert!(receipt.exists());
}

#[test]
fn cfnetwork_resolves_proxy_and_pac_without_changing_system_settings() {
    let dir = tempfile::tempdir().unwrap();
    let binary = dir.path().join("macos_proxy_test");
    assert!(Command::new("xcrun")
        .args([
            "clang",
            "-fobjc-arc",
            "tests/macos_proxy.m",
            "-framework",
            "Foundation",
            "-framework",
            "CFNetwork",
            "-o"
        ])
        .arg(&binary)
        .status()
        .unwrap()
        .success());
    assert!(Command::new(binary).status().unwrap().success());
}

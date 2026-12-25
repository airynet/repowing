fn main() {
    #[cfg(windows)]
    windows_resources();
}

#[cfg(windows)]
fn windows_resources() {
    use std::{env, fs, path::PathBuf};

    println!("cargo:rerun-if-changed=windows/repowing.ico");
    println!("cargo:rerun-if-changed=windows/app.rc");
    println!("cargo:rerun-if-env-changed=REPOWING_BUILD_STAMP");
    // PE's numeric version uses four 16-bit words. Keep the original
    // release string intact, and split the stamp into YYMM and DDHH.
    let (display, numbers) = match env::var("REPOWING_BUILD_STAMP") {
        Ok(stamp) => {
            assert!(stamp.len() == 8 && stamp.bytes().all(|b| b.is_ascii_digit()));
            let high = stamp[..4].parse::<u16>().unwrap();
            let low = stamp[4..].parse::<u16>().unwrap();
            (format!("1.0.0.{stamp}"), format!("1,0,{high},{low}"))
        }
        Err(_) => (
            env!("CARGO_PKG_VERSION").to_owned(),
            format!(
                "{},{},{},0",
                env!("CARGO_PKG_VERSION_MAJOR"),
                env!("CARGO_PKG_VERSION_MINOR"),
                env!("CARGO_PKG_VERSION_PATCH")
            ),
        ),
    };
    println!("cargo:rustc-env=REPOWING_VERSION={display}");
    let rc = include_str!("windows/app.rc")
        .replace("@DISPLAY@", &display)
        .replace("@VERSION@", &numbers);
    let path = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("repowing.rc");
    fs::write(&path, rc).unwrap();
    embed_resource::compile_for(
        path,
        ["repowing-desktop"],
        embed_resource::ParamsIncludeDirs(["windows"]),
    )
    .manifest_required()
    .expect("Windows SDK resource compilation failed");
}

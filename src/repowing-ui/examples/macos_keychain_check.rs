//! Run the Git HTTP test and its askpass helper from the same executable.
//! This matches the keychain ownership model of the installed app.
#[cfg(all(target_os = "macos", not(test)))]
#[path = "../tests/askpass_http.rs"]
mod askpass_http;

fn main() {
    #[cfg(all(target_os = "macos", not(test)))]
    {
        if let Some(code) = repowing_core::credentials::run_askpass() {
            std::process::exit(code);
        }
        askpass_http::check_http(std::env::current_exe().unwrap().into_os_string());
        println!("已验证钥匙串、HTTP 推送、认证失败后切换凭据助手、复用授权、替换及移除凭据");
    }
}

use std::ffi::{c_char, CStr, CString};

extern "C" {
    fn repowing_system_proxy(remote: *const c_char, output: *mut c_char, size: usize) -> bool;
}

pub(super) fn resolve(remote: &url::Url) -> Option<String> {
    // Never send embedded credentials, query tokens or fragments to a PAC script.
    let mut url = remote.clone();
    url.set_password(None).ok()?;
    url.set_username("").ok()?;
    url.set_query(None);
    url.set_fragment(None);
    let remote = CString::new(url.as_str()).ok()?;
    let mut output = [0u8; 1024];
    // SAFETY: both buffers live through this synchronous call. The native
    // implementation writes at most size bytes and never retains the pointers.
    if !unsafe { repowing_system_proxy(remote.as_ptr(), output.as_mut_ptr().cast(), output.len()) }
    {
        return None;
    }
    let value = CStr::from_bytes_until_nul(&output).ok()?.to_str().ok()?;
    super::proxy_url(value, "http")
}

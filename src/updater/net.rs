//! Bounded HTTPS via Windows' TLS stack. The two origins are compile-time constants.
use std::{
    ffi::c_void,
    io::{self, Write},
    ptr::{null, null_mut},
    time::{Duration, Instant},
};
use windows_sys::{Win32::Networking::WinHttp::*, w};
struct Handle(*mut c_void);
impl Handle {
    fn take(raw: *mut c_void) -> io::Result<Self> {
        if raw.is_null() {
            Err(io::Error::last_os_error())
        } else {
            Ok(Self(raw))
        }
    }
}
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            WinHttpCloseHandle(self.0);
        }
    }
}
pub(super) fn get(
    resource: &str,
    limit: u64,
    output: &mut dyn Write,
    progress: &mut dyn FnMut(u64),
) -> io::Result<u64> {
    let (host, path) = if resource == "latest" {
        (
            w!("api.github.com"),
            "/repos/oshoubber/Silah/releases/latest".to_string(),
        )
    } else {
        (
            w!("github.com"),
            format!("/oshoubber/Silah/releases/download/{resource}"),
        )
    };
    let path: Vec<u16> = path.encode_utf16().chain([0]).collect();
    let start = Instant::now();
    unsafe {
        let session = Handle::take(WinHttpOpen(
            w!("Silah-Windows-Update"),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            null(),
            null(),
            0,
        ))?;
        if WinHttpSetTimeouts(session.0, 5000, 5000, 5000, 15000) == 0 {
            return Err(io::Error::last_os_error());
        }
        let server = Handle::take(WinHttpConnect(session.0, host, 443, 0))?;
        let request = Handle::take(WinHttpOpenRequest(
            server.0,
            w!("GET"),
            path.as_ptr(),
            null(),
            null(),
            null(),
            WINHTTP_FLAG_SECURE,
        ))?;
        for (opt, val) in [
            (WINHTTP_OPTION_DISABLE_FEATURE, WINHTTP_DISABLE_COOKIES),
            (
                WINHTTP_OPTION_REDIRECT_POLICY,
                WINHTTP_OPTION_REDIRECT_POLICY_DISALLOW_HTTPS_TO_HTTP,
            ),
        ] {
            if WinHttpSetOption(request.0, opt, (&val as *const u32).cast(), 4) == 0 {
                return Err(io::Error::last_os_error());
            }
        }
        if WinHttpSendRequest(request.0, null(), 0, null(), 0, 0, 0) == 0
            || WinHttpReceiveResponse(request.0, null_mut()) == 0
        {
            return Err(io::Error::last_os_error());
        }
        let mut status = 0u32;
        if WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            null(),
            (&mut status as *mut u32).cast(),
            &mut 4,
            null_mut(),
        ) == 0
            || status != 200
        {
            return Err(io::Error::other(format!("GitHub returned HTTP {status}.")));
        }
        let mut buf = [0u8; 32768];
        let mut total = 0;
        loop {
            if start.elapsed() > Duration::from_secs(180) {
                return Err(io::Error::other("Download timed out."));
            }
            let mut n = 0;
            if WinHttpReadData(request.0, buf.as_mut_ptr().cast(), buf.len() as u32, &mut n) == 0 {
                return Err(io::Error::last_os_error());
            }
            if n == 0 {
                return Ok(total);
            }
            total += n as u64;
            if total > limit {
                return Err(io::Error::other("Update exceeds its size limit."));
            }
            output.write_all(&buf[..n as usize])?;
            progress(total);
        }
    }
}

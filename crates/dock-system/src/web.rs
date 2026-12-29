//! Asks a web server for a short text.

use std::{ffi::c_void, ptr};

use windows::{
    Win32::Networking::WinHttp::*,
    core::{Error, HRESULT, HSTRING, PCWSTR, Result, w},
};

use crate::log;

/// Milliseconds for each part of the way.
const PATIENCE: i32 = 8000;
/// No answer that is wanted here is longer.
const LONGEST: usize = 1 << 20;

struct Handle(*mut c_void);

impl Handle {
    fn new(handle: *mut c_void) -> Result<Self> {
        if handle.is_null() { Err(Error::from_thread()) } else { Ok(Self(handle)) }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: This object's own handle.
        let _ = unsafe { WinHttpCloseHandle(self.0) };
    }
}

/// Waits for the answer to a GET over HTTPS. Sends nothing but the path, which may tell where
/// the user is and what they hear: it stays out of the log.
pub fn get((server, path): (&str, &str)) -> Option<String> {
    let answer = look_up((server, path)).filter(|answer| !answer.is_empty())?;
    Some(String::from_utf8_lossy(&answer).into_owned())
}

/// The same for a file, or for something that may not be there: that is an empty answer.
pub fn look_up((server, path): (&str, &str)) -> Option<Vec<u8>> {
    fetch(server, path, LONGEST, &mut |_| {}).inspect_err(|e| log!("web: {server} does not answer: {e}")).ok()
}

/// Fetches a file of so many bytes, and tells how many there are so far.
pub fn download((server, path): (&str, &str), size: usize, on: &mut dyn FnMut(usize)) -> Option<Vec<u8>> {
    let all = fetch(server, path, size, on).inspect_err(|e| log!("web: {server} gives no file: {e}")).ok()?;
    if all.len() != size {
        log!("web: {server} gave {} bytes of {size}", all.len());
    }
    (all.len() == size).then_some(all)
}

/// Stops once there is more than `most`.
fn fetch(server: &str, path: &str, most: usize, on: &mut dyn FnMut(usize)) -> Result<Vec<u8>> {
    let (server, path) = (HSTRING::from(server), HSTRING::from(path));
    // SAFETY: Every handle outlives those made from it; the buffers are as long as said.
    unsafe {
        let access = WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY;
        let session = Handle::new(WinHttpOpen(w!("Mozilla/5.0"), access, PCWSTR::null(), PCWSTR::null(), 0))?;
        WinHttpSetTimeouts(session.0, PATIENCE, PATIENCE, PATIENCE, PATIENCE)?;
        let server = Handle::new(WinHttpConnect(session.0, &server, INTERNET_DEFAULT_HTTPS_PORT, 0))?;
        let (none, secure) = (PCWSTR::null(), WINHTTP_FLAG_SECURE);
        let request = Handle::new(WinHttpOpenRequest(server.0, w!("GET"), &path, none, none, ptr::null(), secure))?;
        WinHttpSendRequest(request.0, None, None, 0, 0, 0)?;
        WinHttpReceiveResponse(request.0, ptr::null_mut())?;
        let (mut status, mut size) = (0_u32, 4);
        let what = WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER;
        let to = Some((&raw mut status).cast());
        WinHttpQueryHeaders(request.0, what, none, to, &mut size, ptr::null_mut())?;
        if status == HTTP_STATUS_NOT_FOUND {
            return Ok(Vec::new());
        }
        if status != 200 {
            return Err(Error::new(HRESULT(-1), format!("it says {status}")));
        }
        let (mut answer, mut part, mut got) = (Vec::new(), [0_u8; 8192], 1);
        while got > 0 && answer.len() <= most {
            WinHttpReadData(request.0, part.as_mut_ptr().cast(), part.len() as u32, &mut got)?;
            answer.extend_from_slice(&part[..got as usize]);
            on(answer.len());
        }
        Ok(answer)
    }
}

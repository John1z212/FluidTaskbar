//! Work on threads of its own, with COM where it is needed.

use std::thread;

use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize};

use crate::log;

/// Does something with COM on this thread, and lets go of it again.
pub(crate) fn with_com<T>(work: impl FnOnce() -> T) -> T {
    // SAFETY: Both concern this thread only; what `work` made of COM is gone when it returns.
    unsafe {
        let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        let done = work();
        if com.is_ok() {
            CoUninitialize();
        }
        done
    }
}

/// Does something on a thread of its own, as Windows may take seconds for it.
pub fn aside(name: &str, work: impl FnOnce() + Send + 'static) {
    if let Err(e) = thread::Builder::new().name(name.into()).spawn(move || with_com(work)) {
        log!("{name}: no thread for it: {e}");
    }
}

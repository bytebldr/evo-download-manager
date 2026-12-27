mod diagnostics;
mod launcher;
mod stdio;

pub use diagnostics::{collect_diagnostics, repair_registration};
pub use launcher::{is_ws_server_ready, wake_desktop};
pub use stdio::{run_stdio_loop, write_reply};

#[cfg(windows)]
pub mod win_lock {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateMutexW(
            lpMutexAttributes: *mut std::ffi::c_void,
            bInitialOwner: i32,
            lpName: *const u16,
        ) -> *mut std::ffi::c_void;
        fn WaitForSingleObject(hHandle: *mut std::ffi::c_void, dwMilliseconds: u32) -> u32;
        fn ReleaseMutex(hMutex: *mut std::ffi::c_void) -> i32;
        fn CloseHandle(hObject: *mut std::ffi::c_void) -> i32;
    }

    pub struct NamedLock {
        handle: *mut std::ffi::c_void,
    }

    impl NamedLock {
        pub fn acquire(name: &str, timeout_ms: u32) -> Option<Self> {
            let wide: Vec<u16> = OsStr::new(name)
                .encode_wide()
                .chain(std::iter::once(0))
                .collect();
            let handle = unsafe { CreateMutexW(std::ptr::null_mut(), 0, wide.as_ptr()) };
            if handle.is_null() {
                return None;
            }
            let wait_res = unsafe { WaitForSingleObject(handle, timeout_ms) };
            if wait_res == 0 || wait_res == 0x80 {
                Some(Self { handle })
            } else {
                unsafe {
                    CloseHandle(handle);
                }
                None
            }
        }
    }

    impl Drop for NamedLock {
        fn drop(&mut self) {
            unsafe {
                ReleaseMutex(self.handle);
                CloseHandle(self.handle);
            }
        }
    }
}


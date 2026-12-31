#![expect(
    unsafe_code,
    reason = "these few Windows calls have no safe wrapper that is small"
)]

use std::ffi::c_void;
use std::marker::PhantomData;

const ES_CONTINUOUS: u32 = 0x8000_0000;
const ES_SYSTEM_REQUIRED: u32 = 0x0000_0001;
const ERROR_ALREADY_EXISTS: u32 = 183;
const INFINITE: u32 = u32::MAX;
const WAIT_OBJECT_0: u32 = 0;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn SetThreadExecutionState(flags: u32) -> u32;
    fn CreateEventW(
        security: *const c_void,
        manual_reset: i32,
        initial: i32,
        name: *const u16,
    ) -> *mut c_void;
    fn SetEvent(event: *mut c_void) -> i32;
    fn WaitForSingleObject(object: *mut c_void, millis: u32) -> u32;
    fn GetLastError() -> u32;
    fn CloseHandle(object: *mut c_void) -> i32;
}

/// Windows keeps this per thread, so it must not move to another one.
pub struct KeepAwake {
    granted: bool,
    thread: PhantomData<*const ()>,
}

impl KeepAwake {
    pub fn new() -> Self {
        // SAFETY: takes flags by value and touches no memory of ours.
        let before = unsafe { SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED) };
        Self {
            granted: before != 0,
            thread: PhantomData,
        }
    }

    pub fn is_granted(&self) -> bool {
        self.granted
    }
}

impl Drop for KeepAwake {
    fn drop(&mut self) {
        // SAFETY: as above.
        unsafe { SetThreadExecutionState(ES_CONTINUOUS) };
    }
}

/// The first app to claim a name keeps it until it ends, and hears about every later claim.
pub fn claim_name(name: &str, on_later: impl Fn() + Send + 'static) -> bool {
    let name: Vec<u16> = format!("Local\\{name}").encode_utf16().chain([0]).collect();
    // SAFETY: `name` ends with a zero and outlives the call. The error is read at once.
    let (event, error) = unsafe {
        let event = CreateEventW(std::ptr::null(), 0, 0, name.as_ptr());
        (event, GetLastError())
    };
    if event.is_null() {
        return true;
    }
    if error == ERROR_ALREADY_EXISTS {
        // The name exists for as long as anyone has it open, so this app would keep it taken for
        // its own next try.
        // SAFETY: `event` is a valid handle and is not used again.
        unsafe {
            SetEvent(event);
            CloseHandle(event);
        }
        return false;
    }
    let event = event as usize;
    std::thread::spawn(move || {
        // SAFETY: the handle stays open for as long as the process, so also for this thread.
        while unsafe { WaitForSingleObject(event as *mut c_void, INFINITE) } == WAIT_OBJECT_0 {
            on_later();
        }
    });
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    /// After an update the new version asks again and again until the old one has ended.
    #[test]
    fn a_name_is_free_again_when_its_owner_ends_even_for_an_app_that_asked_before() {
        let name = format!("recorder-ends-{}", std::process::id());
        let wide: Vec<u16> = format!("Local\\{name}").encode_utf16().chain([0]).collect();
        // SAFETY: `wide` ends with a zero and outlives the call.
        let owner = unsafe { CreateEventW(std::ptr::null(), 0, 0, wide.as_ptr()) };
        assert!(!owner.is_null());
        assert!(!claim_name(&name, || {}));
        assert!(!claim_name(&name, || {}));
        // SAFETY: `owner` is a valid handle and is not used again.
        assert_ne!(unsafe { CloseHandle(owner) }, 0);
        assert!(claim_name(&name, || {}));
    }
}

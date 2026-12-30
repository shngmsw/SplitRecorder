#![expect(
    unsafe_code,
    reason = "std hides the counter value, and packets can only be compared with the raw one"
)]

#[link(name = "kernel32")]
unsafe extern "system" {
    pub fn QueryPerformanceCounter(out: *mut i64) -> i32;
    pub fn QueryPerformanceFrequency(out: *mut i64) -> i32;
}

pub fn read(function: unsafe extern "system" fn(*mut i64) -> i32) -> i64 {
    let mut value = 0;
    // SAFETY: both functions write one i64 to a valid pointer and nothing else.
    unsafe { function(&raw mut value) };
    value
}

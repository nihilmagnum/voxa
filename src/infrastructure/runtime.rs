use std::{
    cell::Cell,
    ffi::{c_char, c_void},
    ptr,
    sync::Once,
};
use whisper_rs::{WhisperError, whisper_rs_sys as sys};

thread_local! {
    static WHISPER_ERROR: Cell<bool> = const { Cell::new(false) };
}

pub fn initialize_process() {
    static INIT: Once = Once::new();
    // У whisper.cpp и ggml общий обработчик на процесс. Устанавливаем его до запуска потоков.
    INIT.call_once(|| unsafe {
        sys::whisper_log_set(Some(whisper_log), ptr::null_mut());
    });
    #[cfg(feature = "vulkan")]
    super::gpu::run_if_requested();
}

pub fn disable_crash_dumps() {
    use rustix::process::{DumpableBehavior, set_dumpable_behavior};
    set_dumpable_behavior(DumpableBehavior::NotDumpable).expect("Cannot disable crash dumps");
}

pub(crate) fn cpu_only() -> bool {
    std::env::var_os("VOXA_CPU").is_some()
}

// При сбое VAD whisper.cpp 1.8.3 сообщает об ошибке в потоке вызова и возвращает успех.
pub(super) fn checked_whisper_call<T>(call: impl FnOnce() -> Result<T, WhisperError>) -> Option<T> {
    WHISPER_ERROR.set(false);
    let result = call().ok()?;
    (!WHISPER_ERROR.get()).then_some(result)
}

extern "C" fn whisper_log(level: sys::ggml_log_level, _: *const c_char, _: *mut c_void) {
    if level == sys::ggml_log_level_GGML_LOG_LEVEL_ERROR {
        WHISPER_ERROR.set(true);
    }
}

#[test]
fn a_reported_error_invalidates_only_the_current_result() {
    let partial = checked_whisper_call(|| {
        whisper_log(
            sys::ggml_log_level_GGML_LOG_LEVEL_ERROR,
            ptr::null(),
            ptr::null_mut(),
        );
        Ok(42)
    });
    assert_eq!(partial, None);
    assert_eq!(checked_whisper_call(|| Ok(7)), Some(7));
}

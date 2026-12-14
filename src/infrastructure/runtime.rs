pub fn initialize_process() {
    whisper_rs::install_logging_hooks();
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

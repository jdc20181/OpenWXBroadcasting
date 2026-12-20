//! Process isolation, stage 1 (CWXB-219): Go Live and recordings run in a separate on-air process
//! ("openwx-broadcaster --role=output"). If the studio freezes, crashes or is restarted, the
//! stream keeps going on the last picture and the studio picks it up again when it's back; a
//! recording is finished and saved instead of left broken. The studio supervises the process:
//! starts it, pings it, restarts it if it stops answering, and falls back to running everything
//! in one process (Settings > On-air & output) or when the process can't start.
//!
//! Pieces: `shm` (shared-memory frames), `ipc` (versioned messages over loopback with a token),
//! `child` (the on-air process), `client` (the studio side and supervisor).

pub mod child;
pub mod client;
pub mod data_worker;
pub mod export_worker;
pub mod guard;
pub mod map_process;
pub mod ipc;
pub mod output_window;
pub mod program_run;
pub mod program_wire;
pub mod shm;

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// Where the on-air process tells the studio how to reach it.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Rendezvous {
    pub version: u32,
    pub pid: u32,
    pub port: u16,
    pub token: String,
}

/// Where the rendezvous and frame files live (CWX_RUN_DIR overrides it, for tests).
pub fn run_dir() -> PathBuf {
    std::env::var_os("CWX_RUN_DIR").map(PathBuf::from).unwrap_or_else(|| crate::config::config_dir().join("run"))
}

pub fn rendezvous_path() -> PathBuf {
    run_dir().join("output-process.json")
}

pub fn frames_path() -> PathBuf {
    run_dir().join("program-frames.bin")
}

pub fn read_rendezvous() -> Option<Rendezvous> {
    let text = std::fs::read_to_string(rendezvous_path()).ok()?;
    serde_json::from_str(&text).ok()
}

/// A `&'static str` label (model names and similar fixed labels) read on the receiving side:
/// each distinct text is stored once for the life of the process.
pub fn intern(text: String) -> &'static str {
    use std::collections::HashSet;
    use std::sync::{Mutex, OnceLock};
    static NAMES: OnceLock<Mutex<HashSet<&'static str>>> = OnceLock::new();
    let mut set = NAMES.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
    if let Some(found) = set.get(text.as_str()) {
        return found;
    }
    let leaked: &'static str = Box::leak(text.into_boxed_str());
    set.insert(leaked);
    leaked
}

/// This process's working set in MB (supervisor budgets, Live tab).
pub fn memory_mb() -> u32 {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
        use windows::Win32::System::Threading::GetCurrentProcess;
        let mut c = PROCESS_MEMORY_COUNTERS { cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32, ..Default::default() };
        if GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb).is_ok() {
            return (c.WorkingSetSize / (1024 * 1024)) as u32;
        }
        0
    }
    #[cfg(not(windows))]
    0
}

/// True when the process was started as the on-air process.
pub fn is_output_role() -> bool {
    std::env::args().any(|a| a == "--role=output")
}

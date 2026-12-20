//! Process isolation stage 3 (CWXB-219): model-grid downloads and decoding run in their own data
//! process ("openwx-broadcaster --role=data"), one short-lived process per job. GRIB decoding
//! and the big grids are where memory spikes and rare decoder faults live; here a fault ends only
//! that process. The studio supervises each job: a job that goes over its time or memory budget is
//! ended and tried once more, and after that the studio does the work itself (so data still
//! arrives with the isolation setting on or off). Every job is reported in the developer log.

use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use anyhow::{anyhow, Context as _, Result};
use serde::{Deserialize, Serialize};

use crate::{
    config::GeoView,
    futurecast::{ModelLoop, Region, RunPin, Source},
    grid::{GridModel, WxGrid},
};

/// A job longer than this is ended (the in-process fetch has its own network time-outs).
const TIME_BUDGET: Duration = Duration::from_secs(8 * 60);
/// A data process using more than this is ended (the studio then does the job itself).
pub const MEMORY_BUDGET_MB: u32 = 6 * 1024;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Job {
    Grid { view: GeoView, extended: bool, air: bool, model: GridModel, long: bool },
    /// `saved`: only from this run's files on disk (CWXB-109).
    Model { base: String, region: Region, hours: u32, source: Source, pin: Option<RunPin>, saved: Option<i64> },
}

impl Job {
    fn label(&self) -> String {
        match self {
            Job::Grid { model, .. } => format!("{} grid", model.label()),
            Job::Model { source, hours, .. } => format!("{} {hours} h loop", source.label()),
        }
    }
}

#[derive(Serialize, Deserialize)]
enum Payload {
    Grid(WxGrid),
    Model(ModelLoop),
}

async fn do_job(job: Job) -> Result<Payload> {
    Ok(match job {
        Job::Grid { view, extended, air, model, long } => Payload::Grid(crate::grid::fetch(view, extended, air, model, long).await?),
        Job::Model { base, region, hours, source, pin, saved } => Payload::Model(crate::futurecast::fetch(&base, region, hours, source, pin, saved).await?),
    })
}

// ------------------------------------------------------------- data process ---

pub fn is_data_role() -> bool {
    std::env::args().any(|a| a == "--role=data")
}

pub(crate) fn arg_after(flag: &str) -> Option<String> {
    let args: Vec<String> = std::env::args().collect();
    args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1).cloned())
}

/// Entry point for `--role=data --job <file> --out <file>`: runs one job, writes the result
/// (or the error) and exits.
pub fn run_process() -> Result<()> {
    let job: Job = read_job()?;
    if let Some(base) = arg_after("--api-base") {
        crate::net::set_api_base(&base);
    }
    log::info!("data process {}: {}", std::process::id(), job.label());
    let result = crate::net::runtime().block_on(do_job(job)).map_err(|e| format!("{e:#}"));
    write_out(&result)
}

// ------------------------------------------------------------- studio side ---

fn process_memory_mb(pid: u32) -> u32 {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
        use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_VM_READ};
        let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_VM_READ, false, pid) else { return 0 };
        let mut c = PROCESS_MEMORY_COUNTERS { cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32, ..Default::default() };
        let mb = if GetProcessMemoryInfo(h, &mut c, c.cb).is_ok() { (c.WorkingSetSize / (1024 * 1024)) as u32 } else { 0 };
        let _ = CloseHandle(h);
        mb
    }
    #[cfg(not(windows))]
    {
        let _ = pid;
        0
    }
}

/// Runs one job in a helper process (`--role=<role> --job <file> --out <file>`) and waits for
/// it (blocking; call from a worker thread). The process runs at below-normal priority; it is
/// ended when it goes over `time_budget` or `memory_mb` (0 = no memory limit). Returns what it
/// wrote to `--out`. Shared by the data process (stage 3) and the export process (stage 4).
/// Helper processes (data, export) this studio started and is waiting on (CWXB-246).
fn helpers() -> &'static std::sync::Mutex<Vec<u32>> {
    static H: std::sync::OnceLock<std::sync::Mutex<Vec<u32>>> = std::sync::OnceLock::new();
    H.get_or_init(Default::default)
}

static ENDING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn ending() -> bool {
    ENDING.load(std::sync::atomic::Ordering::SeqCst)
}

/// The app is closing or the user cancelled a video: end every helper process this studio
/// started, and any started from now on. Only our own children are ended.
pub fn end_all() {
    ENDING.store(true, std::sync::atomic::Ordering::SeqCst);
    let pids = helpers().lock().map(|h| h.clone()).unwrap_or_default();
    for pid in pids {
        super::client::end_process(pid);
    }
}

pub(crate) fn run_role(exe: &Path, role: &str, job_json: &[u8], label: &str, dir: &Path, time_budget: Duration, memory_mb: u32) -> Result<Vec<u8>> {
    std::fs::create_dir_all(dir)?;
    let id = format!("{}-{}", std::process::id(), uuid::Uuid::new_v4().simple());
    let job_path = dir.join(format!("job-{id}.json"));
    let out_path = dir.join(format!("job-{id}.mpk"));
    std::fs::write(&job_path, job_json)?;
    let mut cmd = std::process::Command::new(exe);
    cmd.arg(format!("--role={role}")).arg("--job").arg(&job_path).arg("--out").arg(&out_path).args(["--api-base", &crate::net::current_api_base()]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // No console window; below-normal priority so the studio and Program stay smooth.
        cmd.creation_flags(0x0800_0000 | 0x0000_4000);
    }
    cmd.stdin(std::process::Stdio::null());
    let started = Instant::now();
    let mut child = cmd.spawn().with_context(|| format!("start the {role} process"))?;
    let pid = child.id();
    helpers().lock().map(|mut h| h.push(pid)).ok();
    let mut peak = 0u32;
    let outcome = loop {
        if ending() {
            let _ = child.kill();
            break Err(anyhow!("the app is closing; the {role} process was ended"));
        }
        if let Some(status) = child.try_wait()? {
            break if status.success() { Ok(()) } else { Err(anyhow!("the {role} process stopped ({status})")) };
        }
        let mb = process_memory_mb(pid);
        peak = peak.max(mb);
        if memory_mb > 0 && mb > memory_mb {
            let _ = child.kill();
            break Err(anyhow!("the {role} process went over its memory budget ({mb} MB > {memory_mb} MB)"));
        }
        if started.elapsed() > time_budget {
            let _ = child.kill();
            break Err(anyhow!("the {role} process took longer than {} s", time_budget.as_secs()));
        }
        std::thread::sleep(Duration::from_millis(200));
    };
    let _ = child.wait();
    helpers().lock().map(|mut h| h.retain(|p| *p != pid)).ok();
    let _ = std::fs::remove_file(&job_path);
    let result = outcome.and_then(|()| std::fs::read(&out_path).with_context(|| format!("read the {role} process result")));
    let _ = std::fs::remove_file(&out_path);
    log::info!(
        "{role} process {pid}: {label} {} in {:.1} s, peak {peak} MB",
        if result.is_ok() { "finished" } else { "failed" },
        started.elapsed().as_secs_f32()
    );
    result
}

/// Runs `job` in a data process and waits for it (blocking; call from a worker thread).
fn run_in_process(exe: &Path, job: &Job, dir: &Path, time_budget: Duration, memory_mb: u32) -> Result<Payload> {
    let bytes = run_role(exe, "data", &serde_json::to_vec(job)?, &job.label(), dir, time_budget, memory_mb)?;
    let r: std::result::Result<Payload, String> = rmp_serde::from_slice(&bytes).context("decode the data process result")?;
    r.map_err(|e| anyhow!(e))
}

/// Writes a helper process's result file.
pub(crate) fn write_out<T: Serialize>(value: &T) -> Result<()> {
    let out_path = PathBuf::from(arg_after("--out").context("--out missing")?);
    let bytes = rmp_serde::to_vec_named(value)?;
    let tmp = out_path.with_extension("tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, &out_path)?;
    Ok(())
}

/// The job file a helper process was started with.
pub(crate) fn read_job<T: for<'de> Deserialize<'de>>() -> Result<T> {
    let job_path = PathBuf::from(arg_after("--job").context("--job missing")?);
    Ok(serde_json::from_slice(&std::fs::read(&job_path)?)?)
}

async fn run(job: Job, isolate: bool) -> Result<Payload> {
    if isolate {
        let j = job.clone();
        let isolated = tokio::task::spawn_blocking(move || -> Result<Payload> {
            let exe = std::env::current_exe().context("find the app")?;
            let dir = super::run_dir().join("data-jobs");
            match run_in_process(&exe, &j, &dir, TIME_BUDGET, MEMORY_BUDGET_MB) {
                Ok(p) => Ok(p),
                Err(e) if e.to_string().contains("data process") => {
                    log::warn!("{}: {e:#}; restarting the data process once", j.label());
                    run_in_process(&exe, &j, &dir, TIME_BUDGET, MEMORY_BUDGET_MB)
                }
                // The job itself failed (network, provider): same answer in the studio.
                Err(e) => Err(e.context("job failed")),
            }
        })
        .await
        .map_err(|e| anyhow!("data worker thread: {e}"))?;
        match isolated {
            Ok(p) => return Ok(p),
            Err(e) if e.to_string().starts_with("job failed") => return Err(anyhow!(e.root_cause().to_string())),
            Err(e) => log::warn!("{}: data process unavailable ({e:#}); doing it in the studio", job.label()),
        }
    }
    do_job(job).await
}

/// The model grid for data layers (stage 3: in the data process when isolation is on).
pub async fn grid(isolate: bool, view: GeoView, extended: bool, air: bool, model: GridModel, long: bool) -> Result<WxGrid> {
    match run(Job::Grid { view, extended, air, model, long }, isolate).await? {
        Payload::Grid(g) => Ok(g),
        Payload::Model(_) => Err(anyhow!("wrong result from the data process")),
    }
}

/// A Futurecast model loop (stage 3: in the data process when isolation is on).
pub async fn model(isolate: bool, base: String, region: Region, hours: u32, source: Source, pin: Option<RunPin>, saved: Option<i64>) -> Result<ModelLoop> {
    match run(Job::Model { base, region, hours, source, pin, saved }, isolate).await? {
        Payload::Model(m) => Ok(m),
        Payload::Grid(_) => Err(anyhow!("wrong result from the data process")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The data process can be ended for going over budget, and a result written by a data
    /// process is read back intact.
    #[test]
    fn budgets_end_a_runaway_process_and_results_round_trip() {
        let dir = std::env::temp_dir().join(format!("cwx-data-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        // A script that waits half a minute stands in for a hung decoder: the time budget ends it.
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("hang.cmd");
        std::fs::write(&exe, "@ping -n 30 127.0.0.1 >nul

").unwrap();
        let job = Job::Grid { view: GeoView { lat: 39.0, lon: -86.0, zoom: 6.0 }, extended: false, air: false, model: GridModel::default(), long: false };
        let started = Instant::now();
        let err = run_in_process(&exe, &job, &dir, Duration::from_secs(1), 0).err().expect("ended");
        assert!(started.elapsed() < Duration::from_secs(5), "ended on time");
        assert!(err.to_string().contains("data process"), "{err}");

        let result: std::result::Result<Payload, String> = Err("provider said 429".into());
        let bytes = rmp_serde::to_vec_named(&result).unwrap();
        let back: std::result::Result<Payload, String> = rmp_serde::from_slice(&bytes).unwrap();
        assert_eq!(back.err().as_deref(), Some("provider said 429"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

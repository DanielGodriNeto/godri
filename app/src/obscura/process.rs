//! The helper process: Obscura's MCP server over HTTP, started on demand with no window, bound
//! to 127.0.0.1 on a random port and protected by a random bearer token. It gets a fresh
//! temporary profile folder that is deleted when the task ends, a nearly empty environment (no
//! API keys, no proxy settings) and a Windows Job Object that kills it when Godri exits, even
//! if Godri crashes.

use std::ffi::{c_void, OsString};
use std::io;
use std::net::{Ipv4Addr, TcpListener};
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, SystemTime};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// Folder-name prefix of every profile, so leftovers can be found and swept.
const PROFILE_PREFIX: &str = "godri-obscura-";
/// A leftover profile older than this belongs to a Godri that died.
const STALE_AFTER: Duration = Duration::from_secs(6 * 3600);

/// What to start: pure data, so tests can check it without starting anything.
#[derive(Debug, PartialEq, Eq)]
pub struct Launch {
    pub exe: PathBuf,
    pub args: Vec<OsString>,
    pub env: Vec<(String, String)>,
    pub profile: PathBuf,
}

/// The command line of the Obscura MCP server. The host is always loopback and never
/// `--allow-private-network`, so the helper keeps its own refusal of local and LAN addresses.
pub fn obscura_launch(exe: &Path, port: u16, stealth: bool, token: &str, profile: &Path) -> Launch {
    let mut args: Vec<OsString> = ["mcp", "--http", "--host", "127.0.0.1", "--port"].map(OsString::from).into();
    args.push(port.to_string().into());
    if stealth {
        args.push("--stealth".into());
    }
    let system_root = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into());
    let env = vec![
        ("SystemRoot".to_string(), system_root.clone()),
        ("PATH".to_string(), format!("{system_root}\\System32")),
        ("TEMP".to_string(), profile.display().to_string()),
        ("TMP".to_string(), profile.display().to_string()),
        ("OBSCURA_STORAGE_DIR".to_string(), profile.display().to_string()),
        ("OBSCURA_MCP_TOKEN".to_string(), token.to_string()),
    ];
    Launch { exe: exe.to_path_buf(), args, env, profile: profile.to_path_buf() }
}

/// A port nobody listens on right now, on loopback.
pub fn free_loopback_port() -> io::Result<u16> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    Ok(listener.local_addr()?.port())
}

// ---- Port owner ----

#[link(name = "iphlpapi")]
extern "system" {
    fn GetExtendedTcpTable(table: *mut c_void, size: *mut u32, order: i32, family: u32, class: i32, reserved: u32) -> u32;
}

const AF_INET: u32 = 2;
const TCP_TABLE_OWNER_PID_LISTENER: i32 = 3;
const ERROR_INSUFFICIENT_BUFFER: u32 = 122;
/// 127.0.0.1 as the table stores it (network order read as a little-endian u32).
const LOOPBACK_V4: u32 = 0x0100_007F;
/// `MIB_TCPROW_OWNER_PID`: state, local addr, local port, remote addr, remote port, owning pid.
const ROW_WORDS: usize = 6;

/// The PIDs listening on loopback (or on every address) at `port`, read from a
/// `MIB_TCPTABLE_OWNER_PID` held as u32 words: the row count, then the rows.
fn owners_in_table(words: &[u32], port: u16) -> Vec<u32> {
    let Some((&count, rows)) = words.split_first() else { return Vec::new() };
    rows.chunks_exact(ROW_WORDS)
        .take(count as usize)
        .filter(|row| (row[1] == LOOPBACK_V4 || row[1] == 0) && u16::from_be(row[2] as u16) == port)
        .map(|row| row[5])
        .collect()
}

/// Every PID that listens on `port` right now. Empty if nobody does or the table cannot be read.
pub fn listener_pids(port: u16) -> Vec<u32> {
    let mut size = 0u32;
    for _ in 0..4 {
        let mut buf = vec![0u32; (size as usize).div_ceil(4).max(1)];
        // SAFETY: `buf` is at least `size` bytes, 4-aligned, and outlives the call; `size` is a valid out pointer.
        let status = unsafe { GetExtendedTcpTable(buf.as_mut_ptr().cast(), &mut size, 0, AF_INET, TCP_TABLE_OWNER_PID_LISTENER, 0) };
        match status {
            0 => return owners_in_table(&buf, port),
            ERROR_INSUFFICIENT_BUFFER => continue,
            _ => return Vec::new(),
        }
    }
    Vec::new()
}

/// The one PID that listens on `port`, or `None` when nobody does.
pub fn listener_pid(port: u16) -> Option<u32> {
    listener_pids(port).first().copied()
}

#[derive(Debug, PartialEq, Eq)]
pub enum OwnerError {
    /// A process other than the helper listens on the port.
    PortTaken,
    /// Nobody listened before the wait ended or the helper died.
    NotReady,
}

/// Whether the helper `pid` is the only process listening on `port`: `Ok(true)` yes,
/// `Ok(false)` nobody yet, `Err(PortTaken)` somebody else is there.
fn check_owner(listeners: &[u32], pid: u32) -> Result<bool, OwnerError> {
    match listeners {
        [] => Ok(false),
        all if all.iter().all(|p| *p == pid) => Ok(true),
        _ => Err(OwnerError::PortTaken),
    }
}

/// Waits until the helper `pid` owns `port` and nobody else does. Nothing is sent to the port:
/// the token must never reach a process that is not the helper.
pub fn verify_owner(port: u16, pid: u32, wait: Duration, mut alive: impl FnMut() -> bool) -> Result<(), OwnerError> {
    verify_owner_with(|| listener_pids(port), pid, wait, &mut alive)
}

fn verify_owner_with(mut listeners: impl FnMut() -> Vec<u32>, pid: u32, wait: Duration, alive: &mut dyn FnMut() -> bool) -> Result<(), OwnerError> {
    let deadline = std::time::Instant::now() + wait;
    loop {
        if check_owner(&listeners(), pid)? {
            return Ok(());
        }
        if !alive() || std::time::Instant::now() >= deadline {
            return Err(OwnerError::NotReady);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// 32 random bytes as 64 hex characters.
pub fn fresh_token() -> io::Result<String> {
    Ok(crate::agent::winsec::random_bytes(32)?.iter().map(|b| format!("{b:02x}")).collect())
}

/// A temporary profile folder, deleted on drop.
#[derive(Debug)]
pub struct Profile(PathBuf);

impl Profile {
    /// A new empty folder named `godri-obscura-<random>` under `base`.
    pub fn create_in(base: &Path) -> io::Result<Self> {
        let id: String = crate::agent::winsec::random_bytes(8)?.iter().map(|b| format!("{b:02x}")).collect();
        let path = base.join(format!("{PROFILE_PREFIX}{id}"));
        std::fs::create_dir_all(base)?;
        std::fs::create_dir(&path)?;
        Ok(Self(path))
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Profile {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Deletes profiles under `base` that an earlier run left behind. Only folders with our prefix
/// and older than `STALE_AFTER` are touched.
pub fn sweep_stale(base: &Path) {
    let Ok(entries) = std::fs::read_dir(base) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let ours = name.to_str().is_some_and(|n| n.starts_with(PROFILE_PREFIX));
        let old = entry.metadata().and_then(|m| m.modified()).ok().and_then(|t| SystemTime::now().duration_since(t).ok()).is_some_and(|age| age > STALE_AFTER);
        if ours && old {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

// ---- Job Object ----

#[repr(C)]
struct BasicLimits {
    per_process_user_time: i64,
    per_job_user_time: i64,
    limit_flags: u32,
    min_working_set: usize,
    max_working_set: usize,
    active_process_limit: u32,
    affinity: usize,
    priority_class: u32,
    scheduling_class: u32,
}

#[repr(C)]
struct ExtendedLimits {
    basic: BasicLimits,
    io: [u64; 6],
    process_memory_limit: usize,
    job_memory_limit: usize,
    peak_process_memory: usize,
    peak_job_memory: usize,
}

#[link(name = "kernel32")]
extern "system" {
    fn CreateJobObjectW(attributes: *mut c_void, name: *const u16) -> isize;
    fn SetInformationJobObject(job: isize, class: i32, info: *mut c_void, len: u32) -> i32;
    fn AssignProcessToJobObject(job: isize, process: isize) -> i32;
    fn CloseHandle(handle: isize) -> i32;
}

const KILL_ON_JOB_CLOSE: u32 = 0x2000;
const EXTENDED_LIMIT_INFORMATION: i32 = 9;

/// A job whose processes die when the last handle to it closes (Godri exiting included).
#[derive(Debug)]
pub struct Job(isize);

impl Job {
    pub fn new() -> io::Result<Self> {
        // SAFETY: null attributes and name are allowed; the handle is closed in `Drop`.
        let handle = unsafe { CreateJobObjectW(std::ptr::null_mut(), std::ptr::null()) };
        if handle == 0 {
            return Err(io::Error::last_os_error());
        }
        let job = Self(handle);
        let mut limits = ExtendedLimits {
            basic: BasicLimits { per_process_user_time: 0, per_job_user_time: 0, limit_flags: KILL_ON_JOB_CLOSE, min_working_set: 0, max_working_set: 0, active_process_limit: 0, affinity: 0, priority_class: 0, scheduling_class: 0 },
            io: [0; 6],
            process_memory_limit: 0,
            job_memory_limit: 0,
            peak_process_memory: 0,
            peak_job_memory: 0,
        };
        // SAFETY: `limits` matches JOBOBJECT_EXTENDED_LIMIT_INFORMATION and outlives the call.
        let ok = unsafe { SetInformationJobObject(job.0, EXTENDED_LIMIT_INFORMATION, (&mut limits as *mut ExtendedLimits).cast(), std::mem::size_of::<ExtendedLimits>() as u32) };
        if ok == 0 { Err(io::Error::last_os_error()) } else { Ok(job) }
    }

    pub fn add(&self, child: &Child) -> io::Result<()> {
        // SAFETY: both handles are valid for the duration of the call.
        let ok = unsafe { AssignProcessToJobObject(self.0, child.as_raw_handle() as isize) };
        if ok == 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        // SAFETY: the handle came from CreateJobObjectW and is closed once. Closing it kills what is in the job.
        unsafe { CloseHandle(self.0) };
    }
}

/// A running helper. Dropping it kills the process and deletes the profile.
#[derive(Debug)]
pub struct Running {
    child: Child,
    _job: Job,
    _profile: Profile,
}

impl Running {
    /// The process id of the helper.
    pub fn id(&self) -> u32 {
        self.child.id()
    }

    pub fn is_alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        // Fields drop after this: the job closes, then the profile folder goes.
    }
}

/// Starts `launch` with no window, no stdio and a clean environment, inside a kill-on-close job.
/// `profile` must be the folder `launch.profile` names; it is deleted when the result drops.
pub fn spawn(launch: &Launch, profile: Profile) -> io::Result<Running> {
    let job = Job::new()?;
    let child = Command::new(&launch.exe)
        .args(&launch.args)
        .env_clear()
        .envs(launch.env.iter().map(|(k, v)| (k, v)))
        .current_dir(&launch.profile)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()?;
    let running = Running { child, _job: job, _profile: profile };
    // On failure `running` drops: the child is killed, so nothing runs outside the job.
    running._job.add(&running.child)?;
    Ok(running)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("godri-proc-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn the_command_line_binds_loopback_only_and_keeps_the_helper_ssrf_guard() {
        let launch = obscura_launch(Path::new("C:\\o\\obscura.exe"), 40123, false, "tok", Path::new("C:\\p"));
        let args: Vec<String> = launch.args.iter().map(|a| a.to_string_lossy().into_owned()).collect();
        assert_eq!(args, ["mcp", "--http", "--host", "127.0.0.1", "--port", "40123"]);
        assert!(!args.iter().any(|a| a.contains("allow-private")));
        assert!(!args.iter().any(|a| a == "--stealth"), "stealth is off unless asked");
    }

    #[test]
    fn stealth_adds_only_its_flag() {
        let on = obscura_launch(Path::new("C:\\o\\obscura.exe"), 1, true, "tok", Path::new("C:\\p"));
        assert_eq!(on.args.last().unwrap(), "--stealth");
        assert_eq!(on.args.len(), 7);
    }

    #[test]
    fn the_environment_is_minimal_and_carries_the_token_and_profile() {
        let launch = obscura_launch(Path::new("C:\\o\\obscura.exe"), 1, false, "secret-token", Path::new("C:\\p"));
        let keys: Vec<&str> = launch.env.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(keys, ["SystemRoot", "PATH", "TEMP", "TMP", "OBSCURA_STORAGE_DIR", "OBSCURA_MCP_TOKEN"]);
        assert!(launch.env.iter().any(|(k, v)| k == "OBSCURA_MCP_TOKEN" && v == "secret-token"));
        assert!(launch.env.iter().any(|(k, v)| k == "OBSCURA_STORAGE_DIR" && v == "C:\\p"));
    }

    #[test]
    fn ports_are_free_loopback_ports_and_tokens_are_long_and_fresh() {
        let port = free_loopback_port().unwrap();
        assert!(port > 0);
        assert!(TcpListener::bind((Ipv4Addr::LOCALHOST, port)).is_ok());
        let (a, b) = (fresh_token().unwrap(), fresh_token().unwrap());
        assert_eq!(a.len(), 64);
        assert_ne!(a, b);
        assert!(a.chars().all(|c| c.is_ascii_hexdigit()));
    }

    #[test]
    fn a_profile_is_created_empty_and_deleted_on_drop() {
        let base = base("profile");
        let profile = Profile::create_in(&base).unwrap();
        let path = profile.path().to_path_buf();
        std::fs::write(path.join("cookies"), b"x").unwrap();
        assert!(path.is_dir());
        drop(profile);
        assert!(!path.exists());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn the_sweep_removes_only_old_folders_with_our_prefix() {
        let base = base("sweep");
        std::fs::create_dir_all(base.join("godri-obscura-old")).unwrap();
        std::fs::create_dir_all(base.join("other-old")).unwrap();
        std::fs::create_dir_all(base.join("godri-obscura-new")).unwrap();
        let old = SystemTime::now() - Duration::from_secs(7 * 3600);
        for name in ["godri-obscura-old", "other-old"] {
            use std::os::windows::fs::OpenOptionsExt;
            const BACKUP_SEMANTICS: u32 = 0x0200_0000; // lets Windows open a folder
            let dir = std::fs::OpenOptions::new().write(true).custom_flags(BACKUP_SEMANTICS).open(base.join(name)).unwrap();
            dir.set_modified(old).unwrap();
        }
        sweep_stale(&base);
        assert!(!base.join("godri-obscura-old").exists());
        assert!(base.join("other-old").exists(), "folders without our prefix stay");
        assert!(base.join("godri-obscura-new").exists(), "fresh folders stay");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn the_job_limit_struct_has_the_windows_layout() {
        assert_eq!(std::mem::size_of::<ExtendedLimits>(), 144);
    }

    fn stand_in(profile: &Path) -> Launch {
        let system = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into());
        Launch { exe: PathBuf::from(format!("{system}\\System32\\ping.exe")), args: ["-n", "60", "127.0.0.1"].map(OsString::from).into(), env: vec![("SystemRoot".into(), system)], profile: profile.to_path_buf() }
    }

    fn wait_until(mut done: impl FnMut() -> bool) -> bool {
        for _ in 0..100 {
            if done() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        false
    }

    #[test]
    fn dropping_the_running_helper_kills_it_and_removes_the_profile() {
        let base = base("run");
        let profile = Profile::create_in(&base).unwrap();
        let path = profile.path().to_path_buf();
        let launch = stand_in(&path);
        let mut running = spawn(&launch, profile).expect("spawn the stand-in");
        assert!(running.is_alive());
        drop(running);
        assert!(wait_until(|| !path.exists()), "profile folder must be gone");
        let _ = std::fs::remove_dir_all(&base);
    }

    fn row(addr: u32, port: u16, pid: u32) -> [u32; ROW_WORDS] {
        [2, addr, u32::from(port.to_be()), 0, 0, pid]
    }

    fn table(rows: &[[u32; ROW_WORDS]]) -> Vec<u32> {
        let mut words = vec![rows.len() as u32];
        words.extend(rows.iter().flatten());
        words
    }

    #[test]
    fn the_table_parser_keeps_loopback_and_wildcard_rows_of_the_port() {
        let words = table(&[row(LOOPBACK_V4, 5000, 11), row(0, 5000, 12), row(LOOPBACK_V4, 5001, 13), row(0x0A00_A8C0, 5000, 14)]);
        assert_eq!(owners_in_table(&words, 5000), [11, 12]);
        assert!(owners_in_table(&table(&[]), 5000).is_empty());
        assert!(owners_in_table(&[], 5000).is_empty());
        assert!(owners_in_table(&[9, 1, 2], 5000).is_empty(), "a truncated table must not panic");
    }

    #[test]
    fn this_process_is_the_owner_of_its_own_listener_and_nobody_else_is() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        assert_eq!(listener_pid(port), Some(std::process::id()));
        assert!(verify_owner(port, std::process::id(), Duration::from_secs(1), || true).is_ok());
        assert_eq!(verify_owner(port, std::process::id().wrapping_add(4), Duration::from_secs(1), || true), Err(OwnerError::PortTaken));
        drop(listener);
        assert_eq!(listener_pid(port), None);
    }

    #[test]
    fn a_port_held_by_this_test_is_refused_for_the_stand_in_child_and_nothing_is_sent() {
        let base = base("owner");
        let profile = Profile::create_in(&base).unwrap();
        let launch = stand_in(profile.path());
        let running = spawn(&launch, profile).expect("spawn the stand-in");
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        let outcome = verify_owner(port, running.id(), Duration::from_secs(1), || true);
        assert_eq!(outcome, Err(OwnerError::PortTaken));
        assert!(listener.accept().is_err(), "verification must not connect to the port");
        drop(running);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn nobody_listening_waits_then_gives_up_or_stops_when_the_helper_dies() {
        let port = free_loopback_port().unwrap();
        let started = std::time::Instant::now();
        assert_eq!(verify_owner(port, 1, Duration::from_millis(200), || true), Err(OwnerError::NotReady));
        assert!(started.elapsed() >= Duration::from_millis(200));
        assert_eq!(verify_owner(port, 1, Duration::from_secs(30), || false), Err(OwnerError::NotReady));
    }

    #[test]
    fn a_second_listener_from_another_process_spoils_the_owner_check() {
        assert_eq!(check_owner(&[7], 7), Ok(true));
        assert_eq!(check_owner(&[7, 8], 7), Err(OwnerError::PortTaken));
        assert_eq!(check_owner(&[], 7), Ok(false));
    }

    #[test]
    fn closing_the_job_kills_the_process_even_without_an_explicit_kill() {
        let base = base("job");
        std::fs::create_dir_all(&base).unwrap();
        let launch = stand_in(&base);
        let mut child = Command::new(&launch.exe).args(&launch.args).stdout(Stdio::null()).creation_flags(CREATE_NO_WINDOW).spawn().unwrap();
        let job = Job::new().unwrap();
        job.add(&child).unwrap();
        assert!(child.try_wait().unwrap().is_none());
        drop(job);
        assert!(wait_until(|| child.try_wait().ok().flatten().is_some()), "the job must take the process down");
        let _ = std::fs::remove_dir_all(&base);
    }
}

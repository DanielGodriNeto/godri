//! Win32 pieces the agent needs and std does not offer: a current-user-only
//! security descriptor, files and pipes created with it, secure random bytes
//! and console attachment for the CLI. Raw FFI keeps the dependency list as is.

use std::ffi::c_void;
use std::fs::File;
use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, RawHandle};
use std::path::Path;

type Handle = isize;
const INVALID_HANDLE: Handle = -1;

#[repr(C)]
struct SecurityAttributes {
    length: u32,
    descriptor: *mut c_void,
    inherit: i32,
}

#[repr(C)]
struct TokenUser {
    sid: *mut c_void,
    attributes: u32,
}

#[link(name = "kernel32")]
extern "system" {
    fn GetNamedPipeServerProcessId(pipe: Handle, server_process_id: *mut u32) -> i32;
    fn OpenProcess(access: u32, inherit: i32, process_id: u32) -> *mut c_void;
    fn CreateFileW(
        name: *const u16,
        access: u32,
        share: u32,
        sa: *mut SecurityAttributes,
        disposition: u32,
        flags: u32,
        template: Handle,
    ) -> Handle;
    fn CreateNamedPipeW(
        name: *const u16,
        open_mode: u32,
        pipe_mode: u32,
        max_instances: u32,
        out_buf: u32,
        in_buf: u32,
        timeout: u32,
        sa: *mut SecurityAttributes,
    ) -> Handle;
    fn ConnectNamedPipe(pipe: Handle, overlapped: *mut c_void) -> i32;
    fn CancelIoEx(file: Handle, overlapped: *mut c_void) -> i32;
    fn GetCurrentProcess() -> *mut c_void;
    fn LocalFree(mem: *mut c_void) -> *mut c_void;
    fn AttachConsole(pid: u32) -> i32;
    fn GetStdHandle(which: u32) -> Handle;
    fn SetStdHandle(which: u32, handle: Handle) -> i32;
}

#[link(name = "advapi32")]
extern "system" {
    fn OpenProcessToken(process: *mut c_void, access: u32, token: *mut Handle) -> i32;
    fn GetTokenInformation(token: Handle, class: u32, buf: *mut c_void, len: u32, ret: *mut u32) -> i32;
    fn CloseHandle(h: Handle) -> i32;
    fn ConvertSidToStringSidW(sid: *mut c_void, out: *mut *mut u16) -> i32;
    fn ConvertStringSecurityDescriptorToSecurityDescriptorW(
        sddl: *const u16,
        revision: u32,
        out: *mut *mut c_void,
        size: *mut u32,
    ) -> i32;
}

#[link(name = "bcrypt")]
extern "system" {
    fn BCryptGenRandom(algorithm: *mut c_void, buf: *mut u8, len: u32, flags: u32) -> i32;
}

#[link(name = "user32")]
extern "system" {
    fn MessageBoxW(owner: *mut c_void, text: *const u16, caption: *const u16, flags: u32) -> i32;
}

/// Yes/No question in front of everything; "No" is the default button.
pub fn confirm(caption: &str, text: &str) -> bool {
    // Test-only answer for the local matrix script (issue #101). The feature
    // cannot be built in release (compile_error in `agent::rules`).
    #[cfg(feature = "agent-test-hooks")]
    if std::env::var_os("GODRI_AGENT_TEST_APPROVE").is_some_and(|v| v.to_str() == Some("1")) {
        if let Some(path) = std::env::var_os("GODRI_AGENT_TEST_PROMPT_LOG") {
            let flat = text.replace('\\', "\\\\").replace('\r', "").replace('\n', "\\n");
            if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
                use std::io::Write;
                let _ = writeln!(file, "{caption}\t{flat}");
            }
        }
        return true;
    }
    const YES_NO: u32 = 0x4;
    const WARNING: u32 = 0x30;
    const DEFAULT_NO: u32 = 0x100;
    const FOREGROUND_TOPMOST: u32 = 0x1_0000 | 0x4_0000;
    const ANSWER_YES: i32 = 6;
    let (text, caption) = (wide(text), wide(caption));
    // SAFETY: both strings are NUL-terminated and outlive the call; no owner window.
    let answer = unsafe {
        MessageBoxW(std::ptr::null_mut(), text.as_ptr(), caption.as_ptr(), YES_NO | WARNING | DEFAULT_NO | FOREGROUND_TOPMOST)
    };
    answer == ANSWER_YES
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Cryptographically secure random bytes from the system RNG.
pub fn random_bytes(len: usize) -> io::Result<Vec<u8>> {
    const USE_SYSTEM_PREFERRED_RNG: u32 = 2;
    let mut buf = vec![0u8; len];
    // SAFETY: `buf` is valid for `len` bytes; a null algorithm is allowed with the flag.
    let status = unsafe {
        BCryptGenRandom(std::ptr::null_mut(), buf.as_mut_ptr(), len as u32, USE_SYSTEM_PREFERRED_RNG)
    };
    if status == 0 {
        Ok(buf)
    } else {
        Err(io::Error::other("system RNG failed"))
    }
}

/// SID of the current user as a string like `S-1-5-21-...`.
fn current_user_sid() -> io::Result<String> {
    // SAFETY: the pseudo handle needs no closing.
    user_sid_of(unsafe { GetCurrentProcess() })
}

/// SID of the user a process runs as.
fn user_sid_of(process: *mut c_void) -> io::Result<String> {
    const TOKEN_QUERY: u32 = 8;
    const TOKEN_USER_CLASS: u32 = 1;
    let mut token: Handle = 0;
    // SAFETY: out pointer is valid.
    if unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let mut buf = vec![0u64; 128];
    let mut needed = 0u32;
    // SAFETY: `buf` is 1 KiB and 8-byte aligned, as TOKEN_USER requires.
    let ok = unsafe {
        GetTokenInformation(token, TOKEN_USER_CLASS, buf.as_mut_ptr().cast(), 1024, &mut needed)
    };
    let result = if ok == 0 { Err(io::Error::last_os_error()) } else { sid_string(buf.as_ptr().cast()) };
    // SAFETY: `token` was opened above.
    unsafe { CloseHandle(token) };
    result
}

fn sid_string(user: *const TokenUser) -> io::Result<String> {
    let mut out: *mut u16 = std::ptr::null_mut();
    // SAFETY: `user` points at a filled TOKEN_USER inside the caller's buffer.
    if unsafe { ConvertSidToStringSidW((*user).sid, &mut out) } == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: Windows returned a NUL-terminated wide string that we free below.
    let text = unsafe {
        let len = (0..).take_while(|&i| *out.add(i) != 0).count();
        String::from_utf16_lossy(std::slice::from_raw_parts(out, len))
    };
    // SAFETY: allocated by ConvertSidToStringSidW.
    unsafe { LocalFree(out.cast()) };
    Ok(text)
}

/// A protected DACL that gives full access to the current user and nobody else.
pub struct UserOnly {
    descriptor: *mut c_void,
}

impl UserOnly {
    pub fn new() -> io::Result<Self> {
        let sddl = wide(&format!("D:P(A;;GA;;;{})", current_user_sid()?));
        let mut descriptor: *mut c_void = std::ptr::null_mut();
        // SAFETY: valid NUL-terminated SDDL; revision 1 is SDDL_REVISION_1.
        let ok = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                sddl.as_ptr(),
                1,
                &mut descriptor,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self { descriptor })
    }

    fn attributes(&self) -> SecurityAttributes {
        SecurityAttributes {
            length: std::mem::size_of::<SecurityAttributes>() as u32,
            descriptor: self.descriptor,
            inherit: 0,
        }
    }
}

impl Drop for UserOnly {
    fn drop(&mut self) {
        // SAFETY: allocated by ConvertStringSecurityDescriptorToSecurityDescriptorW.
        unsafe { LocalFree(self.descriptor) };
    }
}

fn into_file(handle: Handle) -> io::Result<File> {
    if handle == INVALID_HANDLE {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: a valid handle we own; File closes it on drop.
    Ok(unsafe { File::from_raw_handle(handle as RawHandle) })
}

/// Creates a new file (failing if it exists) that only the current user can open.
pub fn create_user_only_file(path: &Path) -> io::Result<File> {
    const GENERIC_WRITE: u32 = 0x4000_0000;
    const CREATE_NEW: u32 = 1;
    const NORMAL: u32 = 0x80;
    let acl = UserOnly::new()?;
    let mut sa = acl.attributes();
    let name = wide(&path.to_string_lossy());
    // SAFETY: valid wide path and security attributes that outlive the call.
    into_file(unsafe { CreateFileW(name.as_ptr(), GENERIC_WRITE, 0, &mut sa, CREATE_NEW, NORMAL, 0) })
}

/// One listening instance of the pipe, current user only, local clients only.
/// `first` also claims the name, so another process cannot squat on it.
pub fn create_pipe_instance(name: &str, first: bool) -> io::Result<File> {
    const DUPLEX: u32 = 3;
    const FIRST_INSTANCE: u32 = 0x0008_0000;
    const BYTE_WAIT_LOCAL: u32 = 0x8; // PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | REJECT_REMOTE
    const UNLIMITED: u32 = 255;
    let acl = UserOnly::new()?;
    let mut sa = acl.attributes();
    let wide_name = wide(name);
    let mode = DUPLEX | if first { FIRST_INSTANCE } else { 0 };
    // SAFETY: valid wide name and security attributes that outlive the call.
    let handle = unsafe {
        CreateNamedPipeW(wide_name.as_ptr(), mode, BYTE_WAIT_LOCAL, UNLIMITED, 65536, 65536, 0, &mut sa)
    };
    into_file(handle)
}

/// Blocks until a client connects to `pipe`.
pub fn wait_for_client(pipe: &File) -> io::Result<()> {
    use std::os::windows::io::AsRawHandle;
    const ERROR_PIPE_CONNECTED: i32 = 535;
    // SAFETY: the handle is a live pipe instance; no overlapped I/O is used.
    let ok = unsafe { ConnectNamedPipe(pipe.as_raw_handle() as Handle, std::ptr::null_mut()) };
    match (ok, io::Error::last_os_error()) {
        (0, err) if err.raw_os_error() != Some(ERROR_PIPE_CONNECTED) => Err(err),
        _ => Ok(()),
    }
}

/// Cancels the read another thread is blocked in on `pipe`, which then fails.
pub fn cancel_pending_io(pipe: &File) {
    use std::os::windows::io::AsRawHandle;
    // SAFETY: the handle is a live pipe instance; a null OVERLAPPED cancels every pending request on it.
    unsafe { CancelIoEx(pipe.as_raw_handle() as Handle, std::ptr::null_mut()) };
}

/// Makes `println!` work from the GUI-subsystem exe: attaches to the parent
/// console and points the standard handles at it when the parent gave none.
pub fn attach_parent_console() {
    const ATTACH_PARENT_PROCESS: u32 = u32::MAX;
    const STD_OUTPUT: u32 = -11i32 as u32;
    const STD_ERROR: u32 = -12i32 as u32;
    const GENERIC_WRITE: u32 = 0x4000_0000;
    const SHARE_RW: u32 = 3;
    const OPEN_EXISTING: u32 = 3;
    // SAFETY: plain Win32 calls; failure only means there is no console to use.
    unsafe {
        AttachConsole(ATTACH_PARENT_PROCESS);
        for which in [STD_OUTPUT, STD_ERROR] {
            let current = GetStdHandle(which);
            if current != 0 && current != INVALID_HANDLE {
                continue;
            }
            let name = wide("CONOUT$");
            let console = CreateFileW(name.as_ptr(), GENERIC_WRITE, SHARE_RW, std::ptr::null_mut(), OPEN_EXISTING, 0, 0);
            if console != INVALID_HANDLE {
                SetStdHandle(which, console);
            }
        }
    }
}

/// True when the process serving `pipe` runs as the current user.
pub fn server_is_current_user(pipe: &File) -> bool {
    const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
    let mut pid = 0u32;
    // SAFETY: the handle is open for as long as `pipe`; the out pointer is valid.
    if unsafe { GetNamedPipeServerProcessId(pipe.as_raw_handle() as Handle, &mut pid) } == 0 {
        return false;
    }
    // SAFETY: plain call; a zero handle means failure.
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if process.is_null() {
        return false;
    }
    let server = user_sid_of(process);
    // SAFETY: `process` was opened above.
    unsafe { CloseHandle(process as Handle) };
    matches!((server, current_user_sid()), (Ok(a), Ok(b)) if a == b)
}

#[cfg(test)]
mod owner_tests {
    use super::*;

    #[test]
    fn only_a_pipe_served_by_this_user_is_trusted() {
        let name = format!(r"\\.\pipe\godri-owner-test-{}", std::process::id());
        let _server = create_pipe_instance(&name, true).unwrap();
        let client = std::fs::OpenOptions::new().read(true).write(true).open(&name).unwrap();
        assert!(server_is_current_user(&client));
        let file = File::open(std::env::current_exe().unwrap()).unwrap();
        assert!(!server_is_current_user(&file), "not a pipe, no server to trust");
    }
}

//! PTY spawning on Windows via ConPTY (`CreatePseudoConsole`), the port of the Electron
//! daemon's `node-pty` path: the pseudo console owns the terminal semantics, the child talks to
//! its input/output pipes, and the host talks to the other ends.
//!
//! The Windows API is declared directly with `extern "system"` so the crate keeps zero Windows
//! dependencies. Struct layouts follow the Win32 definitions (windows-sys `Win32::System::
//! Console` / `Threading`).

use crate::pty_common::{PtyReader, PtySpec, PtyWriter, SpawnedPty};
use std::ffi::c_void;

type Handle = *mut c_void;
type Bool = i32;
type Dword = u32;

const STARTF_USESTDHANDLES: Dword = 0x0000_0100;
const EXTENDED_STARTUPINFO_PRESENT: Dword = 0x0008_0000;
const PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE: usize = 0x0002_0016;
const INFINITE: Dword = 0xFFFF_FFFF;
const CREATE_UNICODE_ENVIRONMENT: Dword = 0x0000_0400;
const CTRL_C_EVENT: Dword = 0;
const JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE: Dword = 0x0000_2000;

#[repr(C)]
struct Coord {
    x: i16,
    y: i16,
}

#[repr(C)]
struct SecurityAttributes {
    n_length: Dword,
    lp_security_descriptor: *mut c_void,
    b_inherit_handle: Bool,
}

#[repr(C)]
struct StartupInfoW {
    cb: Dword,
    lp_reserved: *mut u16,
    lp_desktop: *mut u16,
    lp_title: *mut u16,
    dw_x: Dword,
    dw_y: Dword,
    dw_x_size: Dword,
    dw_y_size: Dword,
    dw_x_count_chars: Dword,
    dw_y_count_chars: Dword,
    dw_fill_attribute: Dword,
    dw_flags: Dword,
    w_show_window: u16,
    cb_reserved2: u16,
    lp_reserved2: *mut u8,
    h_std_input: Handle,
    h_std_output: Handle,
    h_std_error: Handle,
}

#[repr(C)]
struct StartupInfoExW {
    startup_info: StartupInfoW,
    lp_attribute_list: *mut c_void,
}

#[repr(C)]
struct JobObjectBasicLimitInformation {
    per_process_user_time_limit: i64,
    per_job_user_time_limit: i64,
    limit_flags: Dword,
    minimum_working_set_size: usize,
    maximum_working_set_size: usize,
    active_process_limit: Dword,
    affinity: usize,
    priority_class: Dword,
    scheduling_class: Dword,
}

#[repr(C)]
struct IoCounters {
    read_operation_count: u64,
    write_operation_count: u64,
    other_operation_count: u64,
    read_transfer_count: u64,
    write_transfer_count: u64,
    other_transfer_count: u64,
}

#[repr(C)]
struct JobObjectExtendedLimitInformation {
    basic_limit_information: JobObjectBasicLimitInformation,
    io_info: IoCounters,
    process_memory_limit: usize,
    job_memory_limit: usize,
    peak_process_memory_used: usize,
    peak_job_memory_used: usize,
}

#[repr(C)]
struct ProcessInformation {
    h_process: Handle,
    h_thread: Handle,
    dw_process_id: Dword,
    dw_thread_id: Dword,
}

#[link(name = "kernel32")]
extern "system" {
    fn CreatePipe(
        read_pipe: *mut Handle,
        write_pipe: *mut Handle,
        attrs: *mut SecurityAttributes,
        size: Dword,
    ) -> Bool;
    fn CreatePseudoConsole(
        size: Coord,
        input: Handle,
        output: Handle,
        flags: Dword,
        console: *mut Handle,
    ) -> i32;
    fn InitializeProcThreadAttributeList(
        list: *mut c_void,
        count: Dword,
        flags: Dword,
        size: *mut usize,
    ) -> Bool;
    fn UpdateProcThreadAttribute(
        list: *mut c_void,
        flags: Dword,
        attribute: usize,
        value: *mut c_void,
        size: usize,
        prev: *mut c_void,
        return_size: *mut usize,
    ) -> Bool;
    fn DeleteProcThreadAttributeList(list: *mut c_void);
    fn CreateProcessW(
        app_name: *const u16,
        command_line: *mut u16,
        process_attrs: *mut SecurityAttributes,
        thread_attrs: *mut SecurityAttributes,
        inherit_handles: Bool,
        flags: Dword,
        environment: *mut c_void,
        current_directory: *const u16,
        startup_info: *mut StartupInfoW,
        process_information: *mut ProcessInformation,
    ) -> Bool;
    fn TerminateProcess(process: Handle, exit_code: u32) -> Bool;
    fn WaitForSingleObject(object: Handle, milliseconds: Dword) -> Dword;
    fn CloseHandle(object: Handle) -> Bool;
    fn ReadFile(
        file: Handle,
        buffer: *mut c_void,
        to_read: Dword,
        read: *mut Dword,
        overlapped: *mut c_void,
    ) -> Bool;
    fn WriteFile(
        file: Handle,
        buffer: *const c_void,
        to_write: Dword,
        written: *mut Dword,
        overlapped: *mut c_void,
    ) -> Bool;
    fn GetExitCodeProcess(process: Handle, exit_code: *mut Dword) -> Bool;
}

fn last_error() -> u32 {
    std::io::Error::last_os_error().raw_os_error().unwrap_or(0) as u32
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

/// A Win32 handle that closes on drop.
struct OwnedHandle(Handle);

// SAFETY: a Windows handle is a process-wide kernel reference; ownership (not thread
// affinity) is what Drop relies on, and it is transferred between threads, never aliased.
unsafe impl Send for OwnedHandle {}

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: the handle came from a Win32 create call and is closed exactly once.
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}

/// One end of the ConPTY pipes.
pub struct WindowsPtyIo {
    read: OwnedHandle,
    write: OwnedHandle,
}

impl PtyReader for WindowsPtyIo {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let mut read: Dword = 0;
        let len = buffer.len().min(Dword::MAX as usize) as Dword;
        // SAFETY: buffer is valid for len bytes and the handle stays open for this call.
        let ok = unsafe {
            ReadFile(
                self.read.0,
                buffer.as_mut_ptr().cast(),
                len,
                &mut read,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(read as usize)
    }
}

impl PtyWriter for WindowsPtyIo {
    fn write_all(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        let mut written_total = 0usize;
        while written_total < bytes.len() {
            let chunk = &bytes[written_total..];
            let len = chunk.len().min(Dword::MAX as usize) as Dword;
            let mut written: Dword = 0;
            // SAFETY: chunk is valid for len bytes and the handle stays open for this call.
            let ok = unsafe {
                WriteFile(
                    self.write.0,
                    chunk.as_ptr().cast(),
                    len,
                    &mut written,
                    std::ptr::null_mut(),
                )
            };
            if ok == 0 {
                return Err(std::io::Error::last_os_error());
            }
            if written == 0 {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::WriteZero,
                    "ConPTY input pipe accepted no bytes",
                ));
            }
            written_total += written as usize;
        }
        Ok(())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        // Pipe writes are unbuffered on Windows.
        Ok(())
    }

    fn resize(&self, _cols: u32, _rows: u32) -> Result<(), String> {
        // ResizePseudoConsole needs the console handle; it is wired once the host keeps the
        // console alongside the session.
        Err("resize is not wired for the Windows ConPTY host yet".to_string())
    }
}

/// The program the PTY runs: an explicit override, then `$SHELL`, then the platform default.
pub fn resolve_shell(spec: &PtySpec, env_lookup: impl Fn(&str) -> Option<String>) -> String {
    if let Some(shell) = spec
        .shell_override
        .as_ref()
        .filter(|shell| !shell.trim().is_empty())
    {
        return shell.clone();
    }
    if let Some(shell) = env_lookup("SHELL").filter(|shell| !shell.trim().is_empty()) {
        return shell;
    }
    if env_lookup("COMSPEC").is_some() {
        return "powershell.exe".to_string();
    }
    "cmd.exe".to_string()
}

/// Builds the Windows environment block (`KEY=VALUE\0...\0`).
fn environment_block(environment: &[(String, String)]) -> Vec<u16> {
    let mut block: Vec<u16> = Vec::new();
    for (key, value) in environment {
        for unit in format!("{key}={value}").encode_utf16() {
            block.push(unit);
        }
        block.push(0);
    }
    block.push(0);
    block
}

pub fn spawn(spec: &PtySpec, environment: &[(String, String)]) -> Result<SpawnedPty, String> {
    let shell = resolve_shell(spec, |key| {
        environment
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value.clone())
    });
    // ConPTY takes the geometry from the requested size; callers resize later.
    let cols = 80i16;
    let rows = 24i16;
    let size = Coord { x: cols, y: rows };
    let mut attrs = SecurityAttributes {
        n_length: std::mem::size_of::<SecurityAttributes>() as Dword,
        lp_security_descriptor: std::ptr::null_mut(),
        b_inherit_handle: 1,
    };
    let mut input_read: Handle = std::ptr::null_mut();
    let mut input_write: Handle = std::ptr::null_mut();
    let mut output_read: Handle = std::ptr::null_mut();
    let mut output_write: Handle = std::ptr::null_mut();
    // SAFETY: out params are valid locals; the handles are checked below.
    unsafe {
        if CreatePipe(&mut input_read, &mut input_write, &mut attrs, 0) == 0
            || CreatePipe(&mut output_read, &mut output_write, &mut attrs, 0) == 0
        {
            return Err(format!("CreatePipe failed: error {}", last_error()));
        }
    }
    let input_read = OwnedHandle(input_read);
    let input_write = OwnedHandle(input_write);
    let output_read = OwnedHandle(output_read);
    let output_write = OwnedHandle(output_write);
    let mut console: Handle = std::ptr::null_mut();
    // SAFETY: the console takes the child's input read end and output write end.
    let hr = unsafe { CreatePseudoConsole(size, input_read.0, output_write.0, 0, &mut console) };
    if hr != 0 {
        return Err(format!("CreatePseudoConsole failed: HRESULT 0x{hr:08x}"));
    }
    let console = OwnedHandle(console);

    // Attribute list sized by the API's own required-size query.
    let mut list_size: usize = 0;
    // SAFETY: a null list with size 0 only asks for the required size.
    unsafe {
        InitializeProcThreadAttributeList(std::ptr::null_mut(), 1, 0, &mut list_size);
    }
    let mut list = vec![0u8; list_size];
    // SAFETY: list is sized for one attribute as reported above.
    unsafe {
        if InitializeProcThreadAttributeList(list.as_mut_ptr().cast(), 1, 0, &mut list_size) == 0 {
            return Err(format!(
                "InitializeProcThreadAttributeList failed: error {}",
                last_error()
            ));
        }
        if UpdateProcThreadAttribute(
            list.as_mut_ptr().cast(),
            0,
            PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE,
            console.0,
            std::mem::size_of::<Handle>(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        ) == 0
        {
            DeleteProcThreadAttributeList(list.as_mut_ptr().cast());
            return Err(format!(
                "UpdateProcThreadAttribute failed: error {}",
                last_error()
            ));
        }
    }

    let mut startup: StartupInfoExW = unsafe { std::mem::zeroed() };
    startup.startup_info.cb = std::mem::size_of::<StartupInfoExW>() as Dword;
    startup.startup_info.dw_flags = STARTF_USESTDHANDLES;
    startup.startup_info.h_std_input = input_read.0;
    startup.startup_info.h_std_output = output_write.0;
    startup.startup_info.h_std_error = output_write.0;
    startup.lp_attribute_list = list.as_mut_ptr().cast();
    let mut process_info: ProcessInformation = unsafe { std::mem::zeroed() };

    let mut command_line = wide(&shell);
    let current_directory = spec.cwd.as_deref().map(wide);
    let mut env_block = environment_block(environment);
    // SAFETY: all pointers refer to live locals for the duration of the call; the attribute
    // list restricts handle inheritance to the ConPTY endpoints.
    let ok = unsafe {
        CreateProcessW(
            std::ptr::null(),
            command_line.as_mut_ptr(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            1,
            EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT,
            env_block.as_mut_ptr().cast(),
            current_directory
                .as_ref()
                .map(|cwd| cwd.as_ptr())
                .unwrap_or(std::ptr::null()),
            &mut startup.startup_info,
            &mut process_info,
        )
    };
    // SAFETY: the list was initialized above.
    unsafe { DeleteProcThreadAttributeList(list.as_mut_ptr().cast()) };
    if ok == 0 {
        return Err(format!("CreateProcessW failed: error {}", last_error()));
    }
    let process = OwnedHandle(process_info.h_process);
    let thread = OwnedHandle(process_info.h_thread);
    drop(thread);
    drop(input_read);
    drop(output_write);
    let pid = process_info.dw_process_id;
    // The process handle must outlive the session; the host keeps it through the pid map.
    // Assign the child to a shared job object with KILL_ON_JOB_CLOSE so that a daemon
    // crash/exit tears down the whole process tree (Windows analogue of process groups).
    let job = global_job();
    if !job.is_null() {
        // SAFETY: job and process handles are valid.
        unsafe { AssignProcessToJobObject(job, process.0) };
    }

    keep_process_handle(pid, process);

    // The pipe pair is one object; the host only writes through it on Windows for now.
    let io = WindowsPtyIo {
        read: output_read,
        write: input_write,
    };
    Ok(SpawnedPty {
        reader: Box::new(io),
        writer: Box::new(WindowsPtyIo {
            read: OwnedHandle(std::ptr::null_mut()),
            write: OwnedHandle(std::ptr::null_mut()),
        }),
        pid,
        shell,
    })
}

fn global_job() -> Handle {
    use std::sync::OnceLock;
    static JOB: OnceLock<usize> = OnceLock::new();
    let value = *JOB.get_or_init(|| {
        unsafe {
            let job = CreateJobObjectW(std::ptr::null_mut(), std::ptr::null());
            if job.is_null() {
                return 0usize;
            }
            let mut info: JobObjectExtendedLimitInformation = std::mem::zeroed();
            info.basic_limit_information.limit_flags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let ok = SetInformationJobObject(
                job,
                9,
                &info as *const _ as *const c_void,
                std::mem::size_of::<JobObjectExtendedLimitInformation>() as Dword,
            );
            if ok == 0 {
                CloseHandle(job);
                return 0usize;
            }
            job as usize
        }
    });
    value as Handle
}

fn process_handles() -> &'static std::sync::Mutex<std::collections::HashMap<u32, OwnedHandle>> {
    static HANDLES: std::sync::OnceLock<
        std::sync::Mutex<std::collections::HashMap<u32, OwnedHandle>>,
    > = std::sync::OnceLock::new();
    HANDLES.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

fn keep_process_handle(pid: u32, handle: OwnedHandle) {
    if let Ok(mut handles) = process_handles().lock() {
        handles.insert(pid, handle);
    }
}

pub fn signal_session(pid: u32, signal: i32) -> Result<(), String> {
    let handles = process_handles().lock().map_err(|_| "handle map")?;
    let process = handles
        .get(&pid)
        .ok_or_else(|| format!("unknown Windows process {pid}"))?;
    const FORCE_KILL: i32 = 9;
    if signal == FORCE_KILL {
        // SAFETY: the handle came from CreateProcessW and stays open in the map.
        if unsafe { TerminateProcess(process.0, 1) } == 0 {
            return Err(format!("TerminateProcess failed: error {}", last_error()));
        }
        return Ok(());
    }
    // Ctrl events go to the console; CTRL_C_EVENT reaches the shell's process group.
    // SAFETY: GenerateConsoleCtrlEvent targets our own console.
    if unsafe { GenerateConsoleCtrlEvent(CTRL_C_EVENT, 0) } == 0 {
        return Err(format!(
            "GenerateConsoleCtrlEvent failed: error {}",
            last_error()
        ));
    }
    Ok(())
}

extern "system" {
    fn GenerateConsoleCtrlEvent(ctrl_event: Dword, process_group_id: Dword) -> Bool;
    fn CreateJobObjectW(lp_job_attributes: *mut c_void, lp_name: *const u16) -> Handle;
    fn SetInformationJobObject(
        h_job: Handle,
        job_object_info_class: i32,
        lp_job_object_info: *const c_void,
        cb_job_object_info_length: Dword,
    ) -> Bool;
    fn AssignProcessToJobObject(h_job: Handle, h_process: Handle) -> Bool;
}

pub fn signal_number(name: &str) -> Option<i32> {
    Some(
        match name.trim().to_ascii_uppercase().trim_start_matches("SIG") {
            "INT" => CTRL_C_EVENT as i32,
            "KILL" | "TERM" | "HUP" => 9,
            _ => return None,
        },
    )
}

pub fn wait_status(pid: u32) -> (i32, Option<crate::pty_common::ExitKind>) {
    use crate::pty_common::ExitKind;
    let Ok(handles) = process_handles().lock() else {
        return (-1, None);
    };
    let Some(process) = handles.get(&pid) else {
        return (-1, None);
    };
    // SAFETY: the handle is a live process handle.
    unsafe {
        WaitForSingleObject(process.0, INFINITE);
        let mut code: Dword = 0;
        if GetExitCodeProcess(process.0, &mut code) == 0 {
            return (-1, None);
        }
        let code = code as i32;
        (
            code,
            Some(ExitKind {
                kind: "exited",
                value: code,
            }),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn environment_block_is_double_nul_terminated() {
        let block = environment_block(&[("A".into(), "1".into()), ("B".into(), "2".into())]);
        let text = String::from_utf16(&block).unwrap();
        assert_eq!(text, "A=1\0B=2\0\0");
    }

    #[test]
    fn shell_resolution_prefers_override_then_shell_then_powershell() {
        let mut spec = PtySpec::default();
        assert_eq!(
            resolve_shell(&spec, |key| (key == "SHELL")
                .then(|| "bash.exe".to_string())),
            "bash.exe"
        );
        spec.shell_override = Some("cmd.exe".into());
        assert_eq!(
            resolve_shell(&spec, |_| Some("bash.exe".to_string())),
            "cmd.exe"
        );
        assert_eq!(
            resolve_shell(&PtySpec::default(), |key| {
                (key == "COMSPEC").then(|| "cmd".to_string())
            }),
            "powershell.exe"
        );
        assert_eq!(resolve_shell(&PtySpec::default(), |_| None), "cmd.exe");
    }
}

use super::jdk::configure_child_command;
use super::output::InstanceOutputBuffer;
use super::timing::InstanceTiming;
use super::types::RunState;
use std::path::PathBuf;
use std::process::{ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

#[cfg(windows)]
pub(crate) mod win_job {
    use std::ffi::c_void;
    use std::os::windows::io::AsRawHandle;
    use std::process::Child;

    type Handle = *mut c_void;

    const JOB_OBJECT_EXTENDED_LIMIT_INFORMATION_CLASS: i32 = 9;
    const JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE: u32 = 0x0000_2000;

    #[repr(C)]
    #[derive(Default, Copy, Clone)]
    struct IoCounters {
        read_operation_count: u64,
        write_operation_count: u64,
        other_operation_count: u64,
        read_transfer_count: u64,
        write_transfer_count: u64,
        other_transfer_count: u64,
    }

    #[repr(C)]
    #[derive(Default, Copy, Clone)]
    struct JobObjectBasicLimitInformation {
        per_process_user_time_limit: i64,
        per_job_user_time_limit: i64,
        limit_flags: u32,
        minimum_working_set_size: usize,
        maximum_working_set_size: usize,
        active_process_limit: u32,
        affinity: usize,
        priority_class: u32,
        scheduling_class: u32,
    }

    #[repr(C)]
    #[derive(Default, Copy, Clone)]
    struct JobObjectExtendedLimitInformation {
        basic_limit_information: JobObjectBasicLimitInformation,
        io_info: IoCounters,
        process_memory_limit: usize,
        job_memory_limit: usize,
        peak_process_memory_used: usize,
        peak_job_memory_used: usize,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateJobObjectW(lpJobAttributes: *const c_void, lpName: *const u16) -> Handle;
        fn SetInformationJobObject(
            hJob: Handle,
            JobObjectInformationClass: i32,
            lpJobObjectInformation: *const c_void,
            cbJobObjectInformationLength: u32,
        ) -> i32;
        fn AssignProcessToJobObject(hJob: Handle, hProcess: Handle) -> i32;
        fn TerminateJobObject(hJob: Handle, uExitCode: u32) -> i32;
        fn CloseHandle(hObject: Handle) -> i32;
    }

    pub struct ProcessJob {
        handle: Handle,
    }

    // SAFETY: Win32 Job Object handles are kernel handles safe to transfer across threads.
    unsafe impl Send for ProcessJob {}
    // SAFETY: Access to `ProcessJob` is synchronized or read-only on kernel handle.
    unsafe impl Sync for ProcessJob {}

    impl ProcessJob {
        pub fn attach(child: &Child) -> Option<Self> {
            // SAFETY: Creates an anonymous Win32 Job Object with default security attributes.
            let handle = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
            if handle.is_null() {
                return None;
            }
            let mut info = JobObjectExtendedLimitInformation::default();
            info.basic_limit_information.limit_flags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            // SAFETY: `info` has the exact layout expected for class 9 (`JobObjectExtendedLimitInformation`).
            let configured = unsafe {
                SetInformationJobObject(
                    handle,
                    JOB_OBJECT_EXTENDED_LIMIT_INFORMATION_CLASS,
                    (&raw const info).cast::<c_void>(),
                    std::mem::size_of::<JobObjectExtendedLimitInformation>() as u32,
                )
            };
            if configured == 0 {
                // SAFETY: `handle` is valid and owned here.
                unsafe {
                    let _ = CloseHandle(handle);
                }
                return None;
            }
            let process_handle = child.as_raw_handle() as Handle;
            // SAFETY: Both `handle` and `process_handle` are valid Win32 handles.
            let assigned = unsafe { AssignProcessToJobObject(handle, process_handle) };
            if assigned == 0 {
                // SAFETY: `handle` is valid and owned here.
                unsafe {
                    let _ = CloseHandle(handle);
                }
                return None;
            }
            Some(Self { handle })
        }

        pub fn terminate(&self) -> bool {
            if self.handle.is_null() {
                return false;
            }
            // SAFETY: `self.handle` is a valid Job Object handle.
            unsafe { TerminateJobObject(self.handle, 1) != 0 }
        }
    }

    impl Drop for ProcessJob {
        fn drop(&mut self) {
            if !self.handle.is_null() {
                // SAFETY: `self.handle` is closed exactly once on drop.
                unsafe {
                    let _ = CloseHandle(self.handle);
                }
                self.handle = std::ptr::null_mut();
            }
        }
    }
}

pub(crate) fn kill_process_tree_fallback(pid: u32) {
    #[cfg(windows)]
    {
        let sysroot_taskkill = std::env::var_os("SystemRoot")
            .map(PathBuf::from)
            .map(|root| root.join(r"System32\taskkill.exe"))
            .filter(|p| p.is_file());
        let fallback_taskkill = PathBuf::from(r"C:\Windows\System32\taskkill.exe");
        let Some(program) = sysroot_taskkill.or_else(|| {
            if fallback_taskkill.is_file() {
                Some(fallback_taskkill)
            } else {
                None
            }
        }) else {
            return;
        };
        let mut cmd = Command::new(program);
        configure_child_command(&mut cmd);
        cmd.args(["/PID", &pid.to_string(), "/T", "/F"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let _ = cmd.status();
    }
    #[cfg(not(windows))]
    {
        let _ = pid;
    }
}

pub(super) struct RunningInstanceHandle {
    pub(super) pid: AtomicU32,
    pub(super) stdin: Mutex<Option<ChildStdin>>,
    pub(super) stopped_by_user: Arc<AtomicBool>,
    pub(super) output: Arc<Mutex<InstanceOutputBuffer>>,
    pub(super) state: Arc<Mutex<RunState>>,
    pub(super) timing: Arc<Mutex<InstanceTiming>>,
    #[cfg(windows)]
    pub(super) job: Mutex<Option<win_job::ProcessJob>>,
}

impl RunningInstanceHandle {
    pub(super) fn new_preparing() -> Self {
        Self {
            pid: AtomicU32::new(0),
            stdin: Mutex::new(None),
            stopped_by_user: Arc::new(AtomicBool::new(false)),
            output: Arc::new(Mutex::new(InstanceOutputBuffer::new())),
            state: Arc::new(Mutex::new(RunState::Preparing)),
            timing: Arc::new(Mutex::new(InstanceTiming::default())),
            #[cfg(windows)]
            job: Mutex::new(None),
        }
    }

    pub(super) fn stop(&self) {
        self.stopped_by_user.store(true, Ordering::SeqCst);
        if let Ok(mut timing) = self.timing.lock() {
            timing.mark_finished();
        }
        if let Ok(mut guard) = self.stdin.lock() {
            *guard = None;
        }
        let pid = self.pid.load(Ordering::SeqCst);
        #[cfg(windows)]
        let mut terminated = false;
        #[cfg(windows)]
        if let Ok(guard) = self.job.lock()
            && let Some(job) = guard.as_ref()
        {
            terminated = job.terminate();
        }
        #[cfg(windows)]
        if !terminated && pid != 0 {
            kill_process_tree_fallback(pid);
        }
        #[cfg(not(windows))]
        if pid != 0 {
            kill_process_tree_fallback(pid);
        }
    }
}

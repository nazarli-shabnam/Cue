//! Job Object that kills its processes when the last handle closes, i.e. when Cue exits or is killed.
use std::os::windows::io::RawHandle;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
};

/// Raw job handle (kept as an integer so the type is Send + Sync).
pub struct Job(isize);

impl Job {
    pub fn new() -> Result<Job, String> {
        unsafe {
            let h = CreateJobObjectW(None, None).map_err(|e| format!("CreateJobObject: {e}"))?;
            let job = Job(h.0 as isize); // closes the handle on any early return below
            let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            SetInformationJobObject(
                h,
                JobObjectExtendedLimitInformation,
                &info as *const _ as *const _,
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
            .map_err(|e| format!("SetInformationJobObject: {e}"))?;
            Ok(job)
        }
    }

    /// Put a child process (and anything it spawns later) under this job.
    pub fn assign(&self, process: RawHandle) -> Result<(), String> {
        unsafe {
            AssignProcessToJobObject(HANDLE(self.0 as *mut _), HANDLE(process)).map_err(|e| format!("AssignProcessToJobObject: {e}"))
        }
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(HANDLE(self.0 as *mut _));
        }
    }
}

use std::{
    io,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle, RawHandle},
};

use windows::{
    Win32::{
        Foundation::HANDLE,
        System::JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            JOBOBJECT_BASIC_ACCOUNTING_INFORMATION, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
            JobObjectBasicAccountingInformation, JobObjectExtendedLimitInformation,
            QueryInformationJobObject, SetInformationJobObject,
        },
    },
    core::PCWSTR,
};

/// Processes that end together with this app, however it ends.
pub struct Job(OwnedHandle);

impl Job {
    pub fn new() -> io::Result<Self> {
        let job = unsafe {
            let created = CreateJobObjectW(None, PCWSTR::null())?;
            Self(OwnedHandle::from_raw_handle(created.0))
        };
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        unsafe {
            SetInformationJobObject(
                job.handle(),
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast(),
                size_of_val(&limits) as u32,
            )?;
        }
        Ok(job)
    }

    pub fn add(&self, process: RawHandle) -> io::Result<()> {
        unsafe { AssignProcessToJobObject(self.handle(), HANDLE(process))? };
        Ok(())
    }

    pub fn running(&self) -> io::Result<u32> {
        let mut counts = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
        unsafe {
            QueryInformationJobObject(
                Some(self.handle()),
                JobObjectBasicAccountingInformation,
                (&raw mut counts).cast(),
                size_of_val(&counts) as u32,
                None,
            )?;
        }
        Ok(counts.ActiveProcesses)
    }

    fn handle(&self) -> HANDLE {
        HANDLE(self.0.as_raw_handle())
    }
}

#[cfg(test)]
mod tests {
    use std::process::{Command, Stdio};

    use super::*;

    #[test]
    fn a_process_ends_with_its_job() {
        let mut child = Command::new("cmd")
            .args(["/d", "/c", "pause"])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let open_input = child.stdin.take();
        let job = Job::new().unwrap();
        assert_eq!(job.running().unwrap(), 0);
        job.add(child.as_raw_handle()).unwrap();
        assert!(job.running().unwrap() >= 1);
        assert!(child.try_wait().unwrap().is_none());
        drop(job);
        child.wait().unwrap();
        drop(open_input);
    }
}

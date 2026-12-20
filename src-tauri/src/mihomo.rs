use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
    SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub struct MihomoProcess {
    child: Child,
    job: HANDLE,
}

unsafe impl Send for MihomoProcess {}

impl MihomoProcess {
    pub fn find_binary() -> Result<PathBuf, String> {
        let exe_dir = std::env::current_exe()
            .map_err(|e| format!("无法获取程序路径: {e}"))?
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_default();

        let candidates = [
            exe_dir.join("mihomo.exe"),
            exe_dir.join("mihomo-x86_64-pc-windows-msvc.exe"),
            exe_dir.join("binaries").join("mihomo-x86_64-pc-windows-msvc.exe"),
            PathBuf::from("src-tauri/binaries/mihomo-x86_64-pc-windows-msvc.exe"),
        ];

        for c in &candidates {
            if c.exists() {
                return Ok(c.clone());
            }
        }
        Err("未找到 mihomo.exe，请先运行 download-mihomo.ps1 或将其放到 src-tauri/binaries/".into())
    }

    pub fn spawn(exe_path: &Path, config_dir: &Path, config_file: &Path) -> std::io::Result<Self> {
        let child = Command::new(exe_path)
            .args([
                "-d",
                &config_dir.to_string_lossy(),
                "-f",
                &config_file.to_string_lossy(),
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()?;

        let job = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
        if !job.is_null() {
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            unsafe {
                SetInformationJobObject(
                    job,
                    JobObjectExtendedLimitInformation,
                    &info as *const _ as *const _,
                    std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                );
                AssignProcessToJobObject(job, child.as_raw_handle() as HANDLE);
            }
        }

        Ok(Self { child, job })
    }

    /// 内核进程是否还活着（try_wait 顺带回收已退出的子进程，避免僵尸）
    pub fn is_alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    pub fn kill(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for MihomoProcess {
    fn drop(&mut self) {
        self.kill();
        if !self.job.is_null() {
            unsafe { CloseHandle(self.job) };
        }
    }
}

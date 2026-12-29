//! アプリが異常終了したときに、起動した CLI も一緒に終わらせる仕組み。
//!
//! 残った CLI は、次の復元で「ほかのターミナルで開いている」と判定されるため（詳細設計書 7章 No.10）。

use std::io;
use std::os::windows::io::RawHandle;
use std::sync::OnceLock;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
    SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_BREAKAWAY_OK,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
};

/// アプリの終了まで閉じないジョブ。Windows がアプリの終了時に閉じ、中のプログラムを終わらせる。
struct Job(HANDLE);

// ハンドルは、どのスレッドからも使える
unsafe impl Send for Job {}
unsafe impl Sync for Job {}

fn create() -> windows::core::Result<Job> {
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    // 自分から離れることを明示して起動されたプログラムは、対象外
    limits.BasicLimitInformation.LimitFlags =
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_BREAKAWAY_OK;
    unsafe {
        let job = CreateJobObjectW(None, None)?;
        SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            (&raw const limits).cast(),
            size_of_val(&limits) as u32,
        )?;
        Ok(Job(job))
    }
}

/// 起動したプログラムを、アプリと一緒に終わる対象に加える。
pub fn tie_to_app(process: RawHandle) -> io::Result<()> {
    static JOB: OnceLock<Option<Job>> = OnceLock::new();
    let job = JOB
        .get_or_init(|| create().ok())
        .as_ref()
        .ok_or_else(|| io::Error::other("ジョブを作れない"))?;
    unsafe { AssignProcessToJobObject(job.0, HANDLE(process)) }.map_err(io::Error::other)
}

//! 按需启动时跟随主程序退出，避免残留提权进程占用端口和安装文件（仅 Windows）。

use std::sync::Arc;

use crate::supervisor::Supervisor;

/// 主程序退出（包括崩溃或被安装程序结束）时停止核心并退出。
#[cfg(windows)]
pub fn exit_with(pid: u32, supervisor: Arc<Supervisor>) -> Result<(), String> {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};

    use windows::Win32::Foundation::{ERROR_ACCESS_DENIED, HANDLE};
    use windows::Win32::System::Threading::{
        OpenProcess, WaitForSingleObject, INFINITE, PROCESS_SYNCHRONIZE,
    };

    use crate::logging;

    // SAFETY：只申请等待权限，返回的句柄立即交给 OwnedHandle 管理。
    let process = match unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid) } {
        Ok(handle) => unsafe { OwnedHandle::from_raw_handle(handle.0) },
        // 标准用户借用管理员账号授权时可能无权等待，此时由主程序退出前主动关闭。
        Err(err) if err.code() == ERROR_ACCESS_DENIED.to_hresult() => {
            logging::warn(format!("无法跟随主程序 {pid} 退出：{err}"));
            return Ok(());
        }
        Err(err) => return Err(format!("主程序 {pid} 已退出：{err}")),
    };
    std::thread::spawn(move || {
        // SAFETY：句柄由本线程持有，等待期间保持有效。
        unsafe { WaitForSingleObject(HANDLE(process.as_raw_handle()), INFINITE) };
        logging::info("主程序已退出，停止核心并关闭 helper");
        if let Err(err) = supervisor.stop() {
            logging::error(err);
        }
        std::process::exit(0);
    });
    Ok(())
}

#[cfg(not(windows))]
pub fn exit_with(_pid: u32, _supervisor: Arc<Supervisor>) -> Result<(), String> {
    Err("--parent-pid 仅支持 Windows".into())
}

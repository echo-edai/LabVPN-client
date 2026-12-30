//! 以管理员身份启动子进程（仅 Windows）。

use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;

use windows::core::{w, Result, HSTRING, PCWSTR};
use windows::Win32::Foundation::{ERROR_CANCELLED, HANDLE, HWND, WAIT_OBJECT_0};
use windows::Win32::System::Com::{
    CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
};
use windows::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject};
use windows::Win32::UI::Shell::{
    ShellExecuteExW, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS,
    SHELLEXECUTEINFOW,
};
use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;

/// 已提权启动的进程。
pub struct ElevatedProcess(OwnedHandle);

impl ElevatedProcess {
    /// 清理失败时报告确切的进程号。
    pub fn pid(&self) -> u32 {
        unsafe { windows::Win32::System::Threading::GetProcessId(HANDLE(self.0.as_raw_handle())) }
    }

    /// 只把等待超时视为存活。已退出但读不到退出码时也应丢弃句柄。
    pub fn is_running(&self) -> bool {
        let handle = HANDLE(self.0.as_raw_handle());
        unsafe { WaitForSingleObject(handle, 0) == windows::Win32::Foundation::WAIT_TIMEOUT }
    }

    /// 已退出时返回退出码。
    pub fn exit_code(&self) -> Option<u32> {
        let handle = HANDLE(self.0.as_raw_handle());
        let mut code = 0;
        // SAFETY：句柄由 self 持有，调用期间有效。
        unsafe {
            (WaitForSingleObject(handle, 0) == WAIT_OBJECT_0)
                .then(|| GetExitCodeProcess(handle, &mut code))?
                .ok()?;
        }
        Some(code)
    }
}

#[test]
fn exited_handle_is_not_a_running_helper() {
    let child = crate::platform::hidden_command(std::env::current_exe().unwrap())
        .arg("--list")
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let process = ElevatedProcess(child.into());
    let handle = HANDLE(process.0.as_raw_handle());
    assert_eq!(
        unsafe { WaitForSingleObject(handle, 10_000) },
        WAIT_OBJECT_0
    );
    assert!(!process.is_running());
}

/// 弹出 UAC 并隐藏窗口启动程序；用户拒绝时返回 `None`。会阻塞到用户作出选择。
///
/// `owner` 是主窗口句柄，用来让授权窗口出现在最前面。
pub fn run_as_admin(
    owner: Option<isize>,
    program: &Path,
    args: &[String],
) -> std::result::Result<Option<ElevatedProcess>, String> {
    match shell_execute(owner.unwrap_or_default(), program, args) {
        Ok(process) => Ok(Some(process)),
        Err(err) if err.code() == ERROR_CANCELLED.to_hresult() => Ok(None),
        Err(err) => Err(format!("请求管理员权限失败：{err}")),
    }
}

fn shell_execute(owner: isize, program: &Path, args: &[String]) -> Result<ElevatedProcess> {
    let program = HSTRING::from(program);
    let parameters = HSTRING::from(labvpn_core::util::windows_command_line(args));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        hwnd: HWND(owner as _),
        lpVerb: w!("runas"),
        lpFile: PCWSTR(program.as_ptr()),
        lpParameters: PCWSTR(parameters.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    // SAFETY：字符串在调用期间有效；返回的进程句柄立即交给 OwnedHandle 管理。
    unsafe {
        let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        let started = ShellExecuteExW(&mut info);
        if com.is_ok() {
            CoUninitialize();
        }
        started?;
        Ok(ElevatedProcess(OwnedHandle::from_raw_handle(
            info.hProcess.0,
        )))
    }
}

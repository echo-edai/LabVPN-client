//! 桌面端和 helper 共用的进程身份核验。仅检查记录中的单个 PID。

use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};

/// 只接受本程序实际使用的完整参数布局，路径可以含空格。
fn matches(args: &[OsString], dir: &Path, vpn: bool) -> bool {
    let Some(file) = args.last().map(Path::new) else {
        return false;
    };
    if file.parent() != Some(dir) {
        return false;
    }
    let Some(name) = file.file_name().and_then(|s| s.to_str()) else {
        return false;
    };
    if vpn {
        args.len() == 3
            && args[1] == "-config"
            && name.starts_with("config-")
            && name.ends_with(".toml")
    } else {
        args.len() == 5
            && args[1] == "-d"
            && Path::new(&args[2]) == dir
            && args[3] == "-f"
            && (name == "config.yaml" || (name.starts_with("config-") && name.ends_with(".yaml")))
    }
}

/// 调用方从私有 PID 文件读取进程号。路径或参数不符时绝不发送信号。
pub(crate) fn retire(pid: u32, binary: &Path, dir: &Path, vpn: bool) -> io::Result<bool> {
    if pid <= 1 || pid == std::process::id() || pid > i32::MAX as u32 || !dir.is_absolute() {
        return Ok(false);
    }
    if !binary.is_absolute() {
        return Ok(false);
    }
    // 进程退出时可能短暂读不到身份，超过半秒仍不明确就放弃接管。
    let identify = || {
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(500);
        loop {
            let result = native::Process::open(pid).and_then(|process| {
                let Some(process) = process else {
                    return Ok(None);
                };
                let Some((exe, args)) = process.identity()? else {
                    return Ok(None);
                };
                Ok(
                    (matches(&args, dir, vpn) && (exe == binary || same_file(&exe, binary)))
                        .then_some(process),
                )
            });
            match result {
                Ok(process) => return process,
                Err(_) if std::time::Instant::now() < deadline => {
                    std::thread::sleep(std::time::Duration::from_millis(50))
                }
                Err(_) => return None,
            }
        }
    };
    let Some(process) = identify() else {
        return Ok(false);
    };
    match process.terminate() {
        Err(err) if identify().is_some() => Err(err),
        _ => Ok(true),
    }
}

fn same_file(a: &Path, b: &Path) -> bool {
    matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b)
}

#[cfg(unix)]
mod native {
    use super::*;
    use std::os::unix::ffi::OsStringExt;

    extern "C" {
        fn kill(pid: i32, signal: i32) -> i32;
    }

    pub(super) struct Process(i32);

    impl Process {
        pub(super) fn open(pid: u32) -> io::Result<Option<Self>> {
            let process = Self(pid as i32);
            Ok(process.alive()?.then_some(process))
        }

        fn alive(&self) -> io::Result<bool> {
            // 信号 0 仅查存活；进程号已排除 0、负数和 init。
            if unsafe { kill(self.0, 0) } == 0 {
                return Ok(!zombie(self.0));
            }
            let error = io::Error::last_os_error();
            if matches!(error.raw_os_error(), Some(1 | 3)) {
                // EPERM / ESRCH
                Ok(false)
            } else {
                Err(error)
            }
        }

        pub(super) fn identity(&self) -> io::Result<Option<(PathBuf, Vec<OsString>)>> {
            match read_process(self.0) {
                Ok(info) => Ok(Some(info)),
                Err(err) if self.alive()? => Err(err),
                Err(_) => Ok(None),
            }
        }

        pub(super) fn terminate(&self) -> io::Result<()> {
            // 身份刚刚核验过，直接向这个 PID 发信号，避免再启动外部命令。
            if unsafe { kill(self.0, 9) } != 0 && self.alive()? {
                return Err(io::Error::last_os_error());
            }
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
            while self.alive()? {
                if std::time::Instant::now() >= deadline {
                    return Err(io::ErrorKind::TimedOut.into());
                }
                std::thread::sleep(std::time::Duration::from_millis(25));
            }
            Ok(())
        }
    }

    #[cfg(target_os = "macos")]
    fn zombie(pid: i32) -> bool {
        extern "C" {
            fn proc_pidinfo(
                pid: i32,
                flavor: i32,
                arg: u64,
                buf: *mut std::ffi::c_void,
                size: i32,
            ) -> i32;
        }
        // PROC_PIDTBSDINFO 传 arg=1 才包含僵尸，第二个 u32 为 pbi_status，SZOMB = 5。
        let mut info = [0u32; 64];
        let size = std::mem::size_of_val(&info) as i32;
        let read = unsafe { proc_pidinfo(pid, 3, 1, info.as_mut_ptr().cast(), size) };
        read >= 8 && info[1] == 5
    }

    #[cfg(target_os = "linux")]
    fn zombie(pid: i32) -> bool {
        std::fs::read(format!("/proc/{pid}/stat")).is_ok_and(|stat| {
            stat.rsplit(|&b| b == b')')
                .next()
                .is_some_and(|tail| matches!(tail.get(1), Some(b'Z' | b'X')))
        })
    }

    #[cfg(target_os = "linux")]
    fn read_process(pid: i32) -> io::Result<(PathBuf, Vec<OsString>)> {
        let root = PathBuf::from(format!("/proc/{pid}"));
        let exe = std::fs::read_link(root.join("exe"))?;
        let bytes = std::fs::read(root.join("cmdline"))?;
        let args = bytes
            .strip_suffix(&[0])
            .unwrap_or(&bytes)
            .split(|b| *b == 0)
            .map(|arg| OsString::from_vec(arg.to_vec()))
            .collect();
        Ok((exe, args))
    }

    #[cfg(target_os = "macos")]
    fn read_process(pid: i32) -> io::Result<(PathBuf, Vec<OsString>)> {
        use std::ffi::c_void;
        extern "C" {
            fn proc_pidpath(pid: i32, buffer: *mut c_void, size: u32) -> i32;
            fn sysctl(
                mib: *mut i32,
                count: u32,
                buf: *mut c_void,
                size: *mut usize,
                new: *mut c_void,
                new_len: usize,
            ) -> i32;
        }
        let mut path = vec![0; 4096];
        // 两个缓冲区均按传入的字节数分配。KERN_PROCARGS2 返回 argc、路径、填充、argv。
        let len = unsafe { proc_pidpath(pid, path.as_mut_ptr().cast(), path.len() as u32) };
        if len <= 0 {
            return Err(io::Error::last_os_error());
        }
        path.truncate(len as usize);
        let mut mib = [1, 49, pid];
        let mut data = vec![0u8; 1024 * 1024];
        let mut size = data.len();
        if unsafe {
            sysctl(
                mib.as_mut_ptr(),
                3,
                data.as_mut_ptr().cast(),
                &mut size,
                std::ptr::null_mut(),
                0,
            )
        } != 0
        {
            return Err(io::Error::last_os_error());
        }
        data.truncate(size);
        let (argc, rest) = data
            .split_first_chunk::<4>()
            .ok_or(io::ErrorKind::InvalidData)?;
        let args = rest
            .split(|c| *c == 0)
            .skip(1)
            .skip_while(|arg| arg.is_empty())
            .take(u32::from_ne_bytes(*argc) as usize)
            .map(|arg| OsString::from_vec(arg.to_vec()))
            .collect();
        Ok((PathBuf::from(OsString::from_vec(path)), args))
    }
}

#[cfg(windows)]
pub(crate) use native::assign_job;

#[cfg(windows)]
mod native {
    use super::*;
    use std::os::windows::{
        ffi::OsStringExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle, RawHandle},
    };
    use windows::{
        core::{PCWSTR, PWSTR},
        Wdk::System::Threading::{NtQueryInformationProcess, ProcessCommandLineInformation},
        Win32::{
            Foundation::{
                LocalFree, ERROR_ACCESS_DENIED, ERROR_INVALID_PARAMETER, HANDLE, HLOCAL,
                UNICODE_STRING, WAIT_OBJECT_0,
            },
            System::{JobObjects::*, Threading::*},
            UI::Shell::CommandLineToArgvW,
        },
    };

    fn error(err: windows::core::Error) -> io::Error {
        io::Error::other(err.to_string())
    }

    fn job() -> io::Result<OwnedHandle> {
        // 匿名且不可继承，父进程退出时最后一个句柄自动关闭。
        unsafe {
            let job = CreateJobObjectW(None, None).map_err(error)?;
            let owned = OwnedHandle::from_raw_handle(job.0);
            let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                (&raw const info).cast(),
                std::mem::size_of_val(&info) as u32,
            )
            .map_err(error)?;
            Ok(owned)
        }
    }

    /// 父进程一直持有 Job；不会因 tokio 任务或工作线程退出误杀子进程。
    pub(crate) fn assign_job(child: RawHandle) -> io::Result<()> {
        static JOB: std::sync::OnceLock<OwnedHandle> = std::sync::OnceLock::new();
        if JOB.get().is_none() {
            let _ = JOB.set(job()?);
        }
        let job = JOB.get().ok_or(io::ErrorKind::NotFound)?;
        unsafe {
            AssignProcessToJobObject(HANDLE(job.as_raw_handle()), HANDLE(child)).map_err(error)
        }
    }

    pub(super) struct Process(OwnedHandle);
    impl Process {
        pub(super) fn open(pid: u32) -> io::Result<Option<Self>> {
            // 同一个内核对象上核验和终止，避免 PID 复用。
            unsafe {
                match OpenProcess(
                    PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE | PROCESS_SYNCHRONIZE,
                    false,
                    pid,
                ) {
                    Ok(handle) => Ok(Some(Self(OwnedHandle::from_raw_handle(handle.0)))),
                    Err(err)
                        if err.code() == ERROR_INVALID_PARAMETER.to_hresult()
                            || err.code() == ERROR_ACCESS_DENIED.to_hresult() =>
                    {
                        Ok(None)
                    }
                    Err(err) => Err(error(err)),
                }
            }
        }

        pub(super) fn identity(&self) -> io::Result<Option<(PathBuf, Vec<OsString>)>> {
            let handle = HANDLE(self.0.as_raw_handle());
            let mut exe = vec![0u16; 32768];
            let mut size = exe.len() as u32;
            unsafe {
                if WaitForSingleObject(handle, 0) == WAIT_OBJECT_0 {
                    return Ok(None);
                }
                QueryFullProcessImageNameW(
                    handle,
                    PROCESS_NAME_WIN32,
                    PWSTR(exe.as_mut_ptr()),
                    &mut size,
                )
                .map_err(error)?;
                // 使用对齐的缓冲区，按 UNICODE_STRING 的显式长度取出命令行。
                let mut data = vec![0usize; 16384];
                NtQueryInformationProcess(
                    handle,
                    ProcessCommandLineInformation,
                    data.as_mut_ptr().cast(),
                    std::mem::size_of_val(data.as_slice()) as u32,
                    std::ptr::null_mut(),
                )
                .ok()
                .map_err(error)?;
                let line = &*data.as_ptr().cast::<UNICODE_STRING>();
                let start = data.as_ptr() as usize;
                let end = start + std::mem::size_of_val(data.as_slice());
                let ptr = line.Buffer.0 as usize;
                let len = usize::from(line.Length);
                if ptr < start
                    || ptr > end
                    || len > end - ptr
                    || len % 2 != 0
                    || !line.Buffer.0.is_aligned()
                {
                    return Err(io::ErrorKind::InvalidData.into());
                }
                let mut wide = std::slice::from_raw_parts(line.Buffer.0, len / 2).to_vec();
                wide.push(0);
                let mut count = 0;
                let argv = CommandLineToArgvW(PCWSTR(wide.as_ptr()), &mut count);
                if argv.is_null() {
                    return Err(io::Error::last_os_error());
                }
                let args = std::slice::from_raw_parts(argv, count as usize)
                    .iter()
                    .map(|arg| OsString::from_wide(arg.as_wide()))
                    .collect();
                let _ = LocalFree(Some(HLOCAL(argv.cast())));
                Ok(Some((
                    OsString::from_wide(&exe[..size as usize]).into(),
                    args,
                )))
            }
        }

        pub(super) fn terminate(&self) -> io::Result<()> {
            let handle = HANDLE(self.0.as_raw_handle());
            unsafe {
                TerminateProcess(handle, 1).map_err(error)?;
                if WaitForSingleObject(handle, 2000) != WAIT_OBJECT_0 {
                    return Err(io::ErrorKind::TimedOut.into());
                }
            }
            Ok(())
        }
    }

    #[test]
    fn closing_job_reaps_child() {
        use std::os::windows::io::AsRawHandle;
        let job = job().unwrap();
        let mut child = std::process::Command::new("ping.exe")
            .args(["-n", "30", "127.0.0.1"])
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let handle = HANDLE(child.as_raw_handle());
        unsafe {
            AssignProcessToJobObject(HANDLE(job.as_raw_handle()), handle).unwrap();
        }
        drop(job);
        assert_eq!(unsafe { WaitForSingleObject(handle, 5000) }, WAIT_OBJECT_0);
        child.wait().unwrap();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identity_requires_exact_arguments_and_directory() {
        let dir = Path::new("data with spaces");
        let args = [
            "fdu-connect",
            "-config",
            "data with spaces/config-test.toml",
        ]
        .map(OsString::from);
        assert!(matches(&args, dir, true));
        assert!(!matches(&args, Path::new("data"), true));
        assert!(!matches(&args, dir, false));
        let core = [
            "mihomo",
            "-d",
            "data with spaces",
            "-f",
            "data with spaces/config.yaml",
        ]
        .map(OsString::from);
        assert!(matches(&core, dir, false));
        assert!(!matches(&core, Path::new("other"), false));
    }

    #[cfg(unix)]
    #[test]
    fn unreaped_child_counts_as_exited() {
        let mut child = std::process::Command::new("/usr/bin/true").spawn().unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(1);
        let exited = loop {
            if native::Process::open(child.id()).unwrap().is_none() {
                break true;
            }
            if std::time::Instant::now() > deadline {
                break false;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        };
        child.wait().unwrap();
        assert!(exited, "已退出但未被父进程回收的子进程不再存活");
    }

    #[test]
    fn reads_own_image_and_argv_without_a_process_listing() {
        let process = native::Process::open(std::process::id()).unwrap().unwrap();
        let (binary, args) = process.identity().unwrap().unwrap();
        assert!(same_file(&binary, &std::env::current_exe().unwrap()));
        assert_eq!(args, std::env::args_os().collect::<Vec<_>>());
    }
}

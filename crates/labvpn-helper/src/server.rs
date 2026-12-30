//! 回环 TCP JSON-Lines 服务端。

use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::time::Duration;

use labvpn_core::ipc::{
    is_compatible, verify_token, Command, Request, Response, MAX_REQUEST_BYTES, PROTOCOL_VERSION,
};

use crate::logging;
use crate::supervisor::Supervisor;

/// 启动服务（阻塞）。
pub fn run(port: u16, token: String, supervisor: Arc<Supervisor>) -> io::Result<()> {
    let listener = TcpListener::bind(("127.0.0.1", port))?;
    logging::info(format!(
        "helper 已监听 127.0.0.1:{port}（协议 v{PROTOCOL_VERSION}）"
    ));
    run_listener(listener, token, supervisor)
}

#[cfg(unix)]
fn run_listener(
    listener: TcpListener,
    token: String,
    supervisor: Arc<Supervisor>,
) -> io::Result<()> {
    let watcher = unix_signal::SignalWatcher::install()?;
    run_listener_with_watcher(listener, token, supervisor, watcher)
}

#[cfg(unix)]
fn run_listener_with_watcher(
    listener: TcpListener,
    token: String,
    supervisor: Arc<Supervisor>,
    watcher: unix_signal::SignalWatcher,
) -> io::Result<()> {
    use std::os::unix::io::AsRawFd;

    listener.set_nonblocking(true)?;
    let listener_fd = listener.as_raw_fd();

    loop {
        if unix_signal::is_signaled() {
            break;
        }
        let mut pollfds = [
            libc::pollfd {
                fd: listener_fd,
                events: libc::POLLIN,
                revents: 0,
            },
            libc::pollfd {
                fd: watcher.read_fd(),
                events: libc::POLLIN,
                revents: 0,
            },
        ];
        let ready = unsafe { libc::poll(pollfds.as_mut_ptr(), 2, -1) };
        if ready < 0 {
            let err = io::Error::last_os_error();
            if err.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err(err);
        }
        if unix_signal::is_signaled() || (pollfds[1].revents & libc::POLLIN) != 0 {
            break;
        }
        if (pollfds[0].revents & (libc::POLLIN | libc::POLLERR | libc::POLLHUP)) != 0 {
            loop {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        dispatch_connection(stream, &token, &supervisor);
                    }
                    Err(err) if err.kind() == io::ErrorKind::WouldBlock => break,
                    Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
                    Err(err) => {
                        logging::error(format!("接受连接失败: {err}"));
                        break;
                    }
                }
            }
        }
    }

    watcher.drain();
    logging::info("收到终止信号，正在停止核心并退出");
    if let Err(err) = supervisor.stop() {
        logging::warn(format!("收到信号后停止核心失败: {err}"));
    }
    Ok(())
}

#[cfg(not(unix))]
fn run_listener(
    listener: TcpListener,
    token: String,
    supervisor: Arc<Supervisor>,
) -> io::Result<()> {
    for incoming in listener.incoming() {
        match incoming {
            Ok(stream) => dispatch_connection(stream, &token, &supervisor),
            Err(err) => logging::error(format!("接受连接失败: {err}")),
        }
    }
    Ok(())
}

fn dispatch_connection(stream: TcpStream, token: &str, supervisor: &Arc<Supervisor>) {
    let is_loopback = stream
        .peer_addr()
        .map(|addr| addr.ip().is_loopback())
        .unwrap_or(false);
    if !is_loopback {
        logging::warn("拒绝非回环连接");
        let _ = stream.shutdown(std::net::Shutdown::Both);
        return;
    }
    let token = token.to_owned();
    let supervisor = Arc::clone(supervisor);
    // 大配置的读取和反序列化可能慢于后续 StopCore。
    let order = crate::supervisor::next_generation();
    std::thread::spawn(move || {
        if let Err(err) = handle(stream, &token, &supervisor, order) {
            logging::warn(format!("请求处理失败: {err}"));
        }
    });
}

fn handle(
    mut stream: TcpStream,
    token: &str,
    supervisor: &Supervisor,
    order: u64,
) -> io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(30)))?;
    stream.set_write_timeout(Some(Duration::from_secs(30)))?;
    let reader_stream = stream.try_clone()?;
    let mut reader = BufReader::new(reader_stream.take(MAX_REQUEST_BYTES as u64 + 1));
    let mut line = String::new();
    reader.read_line(&mut line)?;
    if line.trim().is_empty() {
        return respond(&mut stream, &Response::failure("空请求"));
    }
    if line.len() > MAX_REQUEST_BYTES {
        return respond(&mut stream, &Response::failure("请求过大"));
    }
    let request: Request = match serde_json::from_str(line.trim_end()) {
        Ok(request) => request,
        Err(err) => {
            return respond(
                &mut stream,
                &Response::failure(format!("请求解析失败: {err}")),
            )
        }
    };
    if !is_compatible(request_protocol_hint(&request)) {
        logging::warn("客户端协议版本可能不兼容");
    }
    if !verify_token(token, &request.token) {
        logging::warn("令牌校验失败，拒绝请求");
        return respond(&mut stream, &Response::failure("认证失败"));
    }

    let (response, shutdown) = dispatch(request.command, supervisor, order);
    respond(&mut stream, &response)?;
    if shutdown {
        logging::info("收到 shutdown，helper 退出");
        std::process::exit(0);
    }
    Ok(())
}

/// 当前协议版本固定，客户端版本在响应中返回；此函数保留用于未来扩展校验。
fn request_protocol_hint(_request: &Request) -> u32 {
    PROTOCOL_VERSION
}

fn respond(stream: &mut TcpStream, response: &Response) -> io::Result<()> {
    let json = serde_json::to_string(response)
        .unwrap_or_else(|_| "{\"ok\":false,\"error\":\"响应序列化失败\"}".to_string());
    stream.write_all(json.as_bytes())?;
    stream.write_all(b"\n")?;
    stream.flush()
}

fn dispatch(command: Command, supervisor: &Supervisor, order: u64) -> (Response, bool) {
    match command {
        Command::Ping => (
            Response {
                status: supervisor.ping_status(),
                ..Response::success()
            },
            false,
        ),
        Command::StartCore {
            config_yaml,
            assets,
        } => match supervisor.start(order, &config_yaml, &assets) {
            Ok(status) => (Response::success().with_status(status), false),
            Err(err) => (
                Response::failure(err).with_status(supervisor.status()),
                false,
            ),
        },
        Command::StopCore => (
            match supervisor.stop_at(order) {
                Ok(status) => Response::success().with_status(status),
                Err(err) => Response::failure(err),
            },
            false,
        ),
        Command::ConfirmCoreReady { pid, generation } => {
            let response = match supervisor.confirm_ready(pid, generation) {
                Ok(status) => Response::success().with_status(status),
                Err(err) => Response::failure(err),
            };
            (response, false)
        }
        Command::RestartCore {
            config_yaml,
            assets,
        } => {
            match supervisor
                .stop_at(order)
                .and_then(|_| supervisor.start(order, &config_yaml, &assets))
            {
                Ok(status) => (Response::success().with_status(status), false),
                Err(err) => (
                    Response::failure(err).with_status(supervisor.status()),
                    false,
                ),
            }
        }
        Command::Status => (Response::success().with_status(supervisor.status()), false),
        Command::Shutdown => match supervisor.stop_at(order) {
            Ok(_) => (Response::success(), true),
            Err(err) => (Response::failure(err), false),
        },
    }
}

#[cfg(unix)]
mod unix_signal {
    use std::io;
    use std::mem::MaybeUninit;
    use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};

    static SHUTDOWN_SIGNALED: AtomicBool = AtomicBool::new(false);
    static SIGNAL_PIPE_WRITE_FD: AtomicI32 = AtomicI32::new(-1);

    pub(super) fn is_signaled() -> bool {
        SHUTDOWN_SIGNALED.load(Ordering::Acquire)
    }

    extern "C" fn handle_shutdown_signal(_sig: libc::c_int) {
        SHUTDOWN_SIGNALED.store(true, Ordering::Release);
        let fd = SIGNAL_PIPE_WRITE_FD.load(Ordering::Acquire);
        if fd >= 0 {
            let byte: u8 = 1;
            let _ = unsafe { libc::write(fd, (&byte as *const u8).cast::<libc::c_void>(), 1) };
        }
    }

    pub(super) struct SignalWatcher {
        read_fd: i32,
        write_fd: i32,
        old_term: Option<libc::sigaction>,
        old_int: Option<libc::sigaction>,
    }

    impl SignalWatcher {
        pub(super) fn install() -> io::Result<Self> {
            SHUTDOWN_SIGNALED.store(false, Ordering::Release);
            let mut fds = [-1i32; 2];
            if unsafe { libc::pipe(fds.as_mut_ptr()) } != 0 {
                return Err(io::Error::last_os_error());
            }
            let read_fd = fds[0];
            let write_fd = fds[1];
            if let Err(err) = configure_pipe_fd(read_fd).and_then(|()| configure_pipe_fd(write_fd))
            {
                unsafe {
                    libc::close(read_fd);
                    libc::close(write_fd);
                }
                return Err(err);
            }
            SIGNAL_PIPE_WRITE_FD.store(write_fd, Ordering::Release);

            let mut watcher = Self {
                read_fd,
                write_fd,
                old_term: None,
                old_int: None,
            };
            watcher.old_term = Some(install_handler(libc::SIGTERM)?);
            watcher.old_int = Some(install_handler(libc::SIGINT)?);
            Ok(watcher)
        }

        pub(super) fn read_fd(&self) -> i32 {
            self.read_fd
        }

        pub(super) fn drain(&self) {
            let mut buf = [0u8; 64];
            loop {
                let n = unsafe {
                    libc::read(
                        self.read_fd,
                        buf.as_mut_ptr().cast::<libc::c_void>(),
                        buf.len(),
                    )
                };
                if n <= 0 {
                    break;
                }
            }
        }
    }

    impl Drop for SignalWatcher {
        fn drop(&mut self) {
            SIGNAL_PIPE_WRITE_FD.store(-1, Ordering::Release);
            if let Some(old) = self.old_term.take() {
                unsafe {
                    libc::sigaction(libc::SIGTERM, &old, std::ptr::null_mut());
                }
            }
            if let Some(old) = self.old_int.take() {
                unsafe {
                    libc::sigaction(libc::SIGINT, &old, std::ptr::null_mut());
                }
            }
            unsafe {
                libc::close(self.read_fd);
                libc::close(self.write_fd);
            }
        }
    }

    fn configure_pipe_fd(fd: i32) -> io::Result<()> {
        let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
        if flags < 0 {
            return Err(io::Error::last_os_error());
        }
        if unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) } < 0 {
            return Err(io::Error::last_os_error());
        }
        let fd_flags = unsafe { libc::fcntl(fd, libc::F_GETFD) };
        if fd_flags < 0 {
            return Err(io::Error::last_os_error());
        }
        if unsafe { libc::fcntl(fd, libc::F_SETFD, fd_flags | libc::FD_CLOEXEC) } < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    fn install_handler(sig: libc::c_int) -> io::Result<libc::sigaction> {
        let mut action = unsafe { MaybeUninit::<libc::sigaction>::zeroed().assume_init() };
        action.sa_sigaction = handle_shutdown_signal as *const () as usize;
        action.sa_flags = libc::SA_RESTART;
        unsafe {
            libc::sigemptyset(&mut action.sa_mask);
        }
        let mut previous = unsafe { MaybeUninit::<libc::sigaction>::zeroed().assume_init() };
        if unsafe { libc::sigaction(sig, &action, &mut previous) } != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(previous)
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn sigterm_stops_and_reaps_supervised_child_before_exiting() {
        let dir = std::env::temp_dir().join(format!("labvpn-srv-sig-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create test dir");
        let fake_core = dir.join("fake-core.sh");
        std::fs::write(&fake_core, "#!/bin/sh\nwhile :; do /bin/sleep 0.05; done\n")
            .expect("write fake core");
        std::fs::set_permissions(&fake_core, std::fs::Permissions::from_mode(0o755))
            .expect("chmod fake core");

        let supervisor = Arc::new(Supervisor::new(fake_core, dir.clone()));
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind ephemeral port");
        let watcher = unix_signal::SignalWatcher::install().expect("install signal watcher");

        supervisor
            .start(
                crate::supervisor::next_generation(),
                "mixed-port: 0\n",
                &BTreeMap::new(),
            )
            .expect("start fake core");
        let child_pid = supervisor.status().pid.expect("child pid") as libc::pid_t;
        assert!(supervisor.status().running);

        let sup_clone = Arc::clone(&supervisor);
        let thread = std::thread::spawn(move || {
            run_listener_with_watcher(
                listener,
                "0123456789abcdef0123456789abcdef".into(),
                sup_clone,
                watcher,
            )
        });

        unsafe {
            libc::raise(libc::SIGTERM);
        }
        let run_result = thread.join().expect("server thread join");
        assert!(run_result.is_ok());
        assert!(!supervisor.status().running);
        assert_eq!(supervisor.status().pid, None);
        let alive = unsafe { libc::kill(child_pid, 0) };
        assert_eq!(alive, -1);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

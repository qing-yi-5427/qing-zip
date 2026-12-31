//! Ordinary opens and keep-only extractions have separate local endpoints.
//! All other shell, installer and COM actions stay in the originating process.
mod request;
use super::{
    current_args,
    delivery::{self, Deliveries},
    pipe::{self, Endpoint, Pipe, Stop},
    Origin,
};
use request::{Channel, Request};
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    io::{self, ErrorKind},
    os::windows::io::{FromRawHandle, OwnedHandle},
    path::{Path, PathBuf},
    sync::{mpsc, Arc},
    thread::{self, JoinHandle},
};
use windows::{
    core::PWSTR,
    Win32::{
        Foundation::HANDLE,
        Security::{
            GetTokenInformation, TokenElevation, TokenSessionId, TokenStatistics, TOKEN_ELEVATION,
            TOKEN_QUERY, TOKEN_STATISTICS,
        },
        System::Threading::{
            GetCurrentProcess, OpenProcess, OpenProcessToken, QueryFullProcessImageNameW,
            PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
        },
        UI::WindowsAndMessaging::AllowSetForegroundWindow,
    },
};

// Fits the Windows command line and working directory even with JSON escaping.
const LIMIT: usize = 512 * 1024;

/// Process identity is checked on both ends *before* sending any paths.
/// The endpoint hash only scopes the namespace, it never grants access.
#[derive(PartialEq, Hash)]
struct Peer {
    image: Vec<u16>,
    logon: (i32, u32),
    elevation: u32,
    session: u32,
}
impl Peer {
    fn read(process: HANDLE) -> windows::core::Result<Self> {
        let mut image = vec![0; 32768];
        let mut n = image.len() as u32;
        let mut raw = HANDLE::default();
        unsafe {
            QueryFullProcessImageNameW(
                process,
                PROCESS_NAME_WIN32,
                PWSTR(image.as_mut_ptr()),
                &mut n,
            )?;
            OpenProcessToken(process, TOKEN_QUERY, &mut raw)?;
        }
        image.truncate(n as usize);
        let token = unsafe { OwnedHandle::from_raw_handle(raw.0) };
        let mut stats = TOKEN_STATISTICS::default();
        let mut elevation = TOKEN_ELEVATION::default();
        let mut session = 0u32;
        let mut size = 0;
        let token = pipe::handle(&token);
        unsafe {
            GetTokenInformation(
                token,
                TokenStatistics,
                Some(std::ptr::from_mut(&mut stats).cast()),
                std::mem::size_of_val(&stats) as u32,
                &mut size,
            )?;
            GetTokenInformation(
                token,
                TokenElevation,
                Some(std::ptr::from_mut(&mut elevation).cast()),
                std::mem::size_of_val(&elevation) as u32,
                &mut size,
            )?;
            GetTokenInformation(
                token,
                TokenSessionId,
                Some(std::ptr::from_mut(&mut session).cast()),
                std::mem::size_of_val(&session) as u32,
                &mut size,
            )?;
        }
        let auth = stats.AuthenticationId;
        Ok(Self {
            image,
            logon: (auth.HighPart, auth.LowPart),
            elevation: elevation.TokenIsElevated,
            session,
        })
    }

    fn verify(&self, pid: u32) -> io::Result<()> {
        let other = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }
            .map_err(io::Error::other)?;
        let process = unsafe { OwnedHandle::from_raw_handle(other.0) };
        if Self::read(pipe::handle(&process)).map_err(io::Error::other)? != *self {
            return Err(ErrorKind::PermissionDenied.into());
        }
        Ok(())
    }
    fn name(&self, profile: &Path, channel: Channel) -> String {
        self.namespace(
            profile,
            std::env::var_os("QING_ZIP_ISOLATED").is_some(),
            channel,
        )
    }
    fn namespace(&self, profile: &Path, isolated: bool, channel: Channel) -> String {
        let mut hash = DefaultHasher::new();
        self.hash(&mut hash);
        profile.hash(&mut hash);
        isolated.hash(&mut hash);
        env!("CARGO_PKG_VERSION").hash(&mut hash);
        format!(
            r"\\.\pipe\qing-zip.{}.v1.{:016x}",
            channel.name(),
            hash.finish()
        )
    }
}

fn forward(pipe: Pipe, peer: &Peer, channel: Channel, request: Request) -> io::Result<()> {
    let server = pipe.peer_pid(true)?;
    peer.verify(server)?;
    let packet = serde_json::to_vec(&request)?;
    if packet.len() > LIMIT {
        return Err(ErrorKind::InvalidInput.into());
    }
    let stop = Stop::new()?;
    unsafe {
        let _ = AllowSetForegroundWindow(server);
    }
    pipe.write(&stop, &(packet.len() as u32).to_le_bytes())?;
    // If the payload reached the listener but the reply was lost, launching
    // another worker here could extract the same archive twice.
    let uncertain = |error: io::Error| {
        io::Error::new(
            error.kind(),
            format!(
                "未能确认请求是否送达，请先检查{}中的任务。{error}",
                channel.window()
            ),
        )
    };
    pipe.write(&stop, &packet).map_err(uncertain)?;
    let mut accepted = [0];
    pipe.read(&stop, &mut accepted).map_err(uncertain)?;
    match accepted[0] {
        delivery::ACCEPTED => {}
        delivery::CLOSING => {
            return Err(io::Error::new(
                ErrorKind::WouldBlock,
                format!("{}正在退出，未接收请求。请在关闭后重试。", channel.window()),
            ))
        }
        delivery::FULL => {
            return Err(io::Error::new(
                ErrorKind::WouldBlock,
                format!("{}的等待队列已满，未接收请求。", channel.window()),
            ))
        }
        _ => return Err(uncertain(ErrorKind::InvalidData.into())),
    }
    // Confirm receipt so the listener can DisconnectNamedPipe immediately.
    let _ = pipe.write(&stop, &[1]);
    Ok(())
}

fn receive(
    pipe: &Pipe,
    peer: &Peer,
    channel: Channel,
    stop: &Stop,
    queue: &mpsc::SyncSender<Request>,
    deliveries: &Deliveries,
) -> io::Result<()> {
    peer.verify(pipe.peer_pid(false)?)?;
    let mut header = [0; 4];
    pipe.read(stop, &mut header)?;
    let size = u32::from_le_bytes(header) as usize;
    if !(1..=LIMIT).contains(&size) {
        return Err(ErrorKind::InvalidData.into());
    }
    let mut packet = vec![0; size];
    pipe.read(stop, &mut packet)?;
    let request = Request::decode(channel, &packet)?;
    let response = deliveries.admit(|| queue.try_send(request).is_ok());
    pipe.write(stop, &[response])?;
    pipe.read(stop, &mut [0])
}

/// Keep this guard alive until the primary workspace shuts down.
#[must_use]
pub struct Primary {
    stop: Arc<Stop>,
    listener: Option<JoinHandle<()>>,
    deliveries: Deliveries,
}

/// The first process owns the first opening turn even if its argument
/// resolution is slow. The listener can still acknowledge other launches.
/// Dropping the reservation (including on startup failure) releases the queue.
#[must_use]
pub struct InitialOpen {
    request: Request,
    ready: mpsc::Sender<()>,
}

impl InitialOpen {
    pub(super) fn enqueue(self) -> Option<String> {
        let first = self.request.enqueue(Origin::Startup);
        // Only the ordering of accepted paths matters. Let later requests
        // resolve while the first package is being prepared.
        let _ = self.ready.send(());
        first
    }
}

impl Primary {
    pub fn deliveries(&self) -> Deliveries {
        self.deliveries.clone()
    }
}

impl Drop for Primary {
    fn drop(&mut self) {
        self.stop.signal();
        if let Some(listener) = self.listener.take() {
            let _ = listener.join();
        }
    }
}

fn claim(
    profile: &Path,
    request: Request,
    wake: impl Fn() + Send + 'static,
) -> io::Result<Option<(Primary, InitialOpen)>> {
    let channel = request.check()?;
    let peer = Peer::read(unsafe { GetCurrentProcess() }).map_err(io::Error::other)?;
    let pipe = match pipe::connect_or_bind(&peer.name(profile, channel))? {
        Endpoint::Server(pipe) => pipe,
        Endpoint::Client(pipe) => {
            forward(pipe, &peer, channel, request)?;
            return Ok(None);
        }
    };
    let stop = Arc::new(Stop::new()?);
    let (tx, rx) = mpsc::sync_channel::<Request>(16);
    let (ready, initial) = mpsc::channel();
    // Filesystem discovery (including UNC paths) must not delay the pipe
    // handshake, the main window, or shutdown of the listener.
    let deliveries = Deliveries::default();
    let dispatch = deliveries.clone();
    let listener_deliveries = deliveries.clone();
    let dispatch_stop = stop.clone();
    thread::Builder::new()
        .name("open-arguments".into())
        .spawn(move || {
            // This wait is confined to the dispatch worker. Disconnection
            // means the primary launch was cancelled before queueing.
            let _ = initial.recv();
            while let Ok(packet) = rx.recv() {
                if dispatch_stop.signalled() {
                    break;
                }
                packet.enqueue(Origin::Forwarded);
                dispatch.resolved();
                if !dispatch_stop.signalled() {
                    wake();
                }
            }
        })?;
    let listener_stop = stop.clone();
    let listener = thread::Builder::new()
        .name("open-listener".into())
        .spawn(move || {
            while !listener_stop.signalled() {
                if pipe.accept(&listener_stop).is_ok() {
                    let _ = receive(
                        &pipe,
                        &peer,
                        channel,
                        &listener_stop,
                        &tx,
                        &listener_deliveries,
                    );
                } else if !listener_stop.signalled() {
                    // Do not spin on a persistent local resource failure.
                    thread::sleep(std::time::Duration::from_millis(40));
                }
                pipe.disconnect();
            }
        })?;
    Ok(Some((
        Primary {
            stop,
            listener: Some(listener),
            deliveries,
        },
        InitialOpen { request, ready },
    )))
}

/// None means a running window accepted this request. Only the primary
/// should pass its InitialOpen to queue_startup and drain after each wakeup.
pub fn claim_or_forward(
    wake: impl Fn() + Send + Sync + 'static,
) -> Result<Option<(Primary, InitialOpen)>, String> {
    let cwd = std::env::current_dir().map_err(|error| error.to_string())?;
    let request = Request::new(cwd, current_args())?;
    let profile = PathBuf::from(std::env::var_os("LOCALAPPDATA").ok_or("本地配置目录不可用")?);
    if !profile.is_absolute() {
        return Err("请检查本地配置目录是否为完整路径。".into());
    }
    claim(&profile, request, wake).map_err(|error| format!("无法与 qing-zip 通信。{error}"))
}
#[cfg(test)]
mod keep_tests;
#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        process::Command,
        time::{Duration, Instant},
    };

    fn request(cwd: &Path, name: &str) -> Request {
        Request::Open {
            cwd: cwd.to_owned(),
            args: vec!["qing-zip.exe".into(), name.into()],
        }
    }

    #[test]
    fn forward_child() {
        let Some(dir) = std::env::var_os("QING_NATIVE_TEST_PROFILE") else {
            return;
        };
        let profile = PathBuf::from(dir);
        let name = std::env::var("QING_NATIVE_TEST_FILE").unwrap();
        let mut args = vec!["qing-zip.exe".into(), name.clone()];
        match std::env::var("QING_NATIVE_TEST_LAUNCH").as_deref() {
            Ok("keep") => args.insert(1, super::super::QUICK_KEEP.into()),
            Ok("mixed") => {
                args.extend(["不存在.zip", "--unrecognized", "第二份.zip"].map(str::to_string))
            }
            Ok("limit") => args.resize(super::super::OPEN_LIMIT + 2, name),
            _ => {}
        }
        let packet = Request::new(profile.clone(), args).unwrap();
        assert!(claim(&profile, packet, || {}).unwrap().is_none());
    }

    fn acknowledged_client(profile: &Path, name: &str) {
        let status = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "instance::handoff::tests::forward_child"])
            .env("QING_NATIVE_TEST_PROFILE", profile)
            .env("QING_NATIVE_TEST_FILE", name)
            .env_remove("QING_NATIVE_TEST_LAUNCH")
            .stdout(std::process::Stdio::null())
            .status()
            .unwrap();
        assert!(status.success());
    }

    #[test]
    fn initial_launch_precedes_an_acknowledged_second_instance() {
        use crate::instance::{take_pending_archives, take_pending_launch_issues};
        let _guard = crate::instance::tests::serial();
        let root = tempfile::tempdir().unwrap();
        let profile = root.path();
        for name in ["first.txt", "second.txt"] {
            fs::write(profile.join(name), b"ordinary").unwrap();
        }
        let (send, receive) = mpsc::channel();
        let (primary, first) = claim(profile, request(profile, "first.txt"), move || {
            send.send(()).unwrap()
        })
        .unwrap()
        .unwrap();
        // Hold the original turn until the other process has received an
        // acknowledgment and exited. No slow filesystem or timing assumption.
        acknowledged_client(profile, "second.txt");
        acknowledged_client(profile, "first.txt");
        let deliveries = primary.deliveries();
        assert!(!deliveries.close_if_idle());
        assert!(receive.try_recv().is_err());
        assert!(take_pending_archives().is_empty());
        crate::instance::queue_startup(Some(first));
        for _ in 0..2 {
            receive.recv_timeout(Duration::from_secs(5)).unwrap();
        }
        assert!(!deliveries.close_if_idle());
        deliveries.begin_drain();
        let (opened, turns): (Vec<_>, Vec<_>) =
            crate::instance::take_pending_opens().into_iter().unzip();
        assert_eq!(
            turns,
            [2, 1],
            "the last handoff chose the startup file again"
        );
        assert!(take_pending_launch_issues().is_none());
        let order: Vec<_> = opened
            .iter()
            .map(|s| Path::new(s).file_name().unwrap().to_str().unwrap())
            .collect();
        assert_eq!(order, ["first.txt", "second.txt"]);
        assert!(deliveries.close_if_idle());
        assert!(matches!(
            claim(profile, request(profile, "first.txt"), || {}),
            Err(e) if e.kind() == ErrorKind::WouldBlock && e.to_string().contains("正在退出")
        ));
    }

    #[test]
    fn failed_or_cancelled_startup_releases_accepted_requests() {
        use crate::instance::{take_pending_archives, take_pending_launch_issues};
        let _guard = crate::instance::tests::serial();
        for cancelled in [false, true] {
            let root = tempfile::tempdir().unwrap();
            let profile = root.path();
            fs::write(profile.join("later.txt"), b"ordinary").unwrap();
            let (send, receive) = mpsc::channel();
            let (_primary, first) = claim(profile, request(profile, "missing.txt"), move || {
                send.send(()).unwrap()
            })
            .unwrap()
            .unwrap();
            acknowledged_client(profile, "later.txt");
            if cancelled {
                drop(first);
            } else {
                crate::instance::queue_startup(Some(first));
            }
            receive.recv_timeout(Duration::from_secs(5)).unwrap();
            let opened = take_pending_archives();
            assert_eq!(opened.len(), 1);
            assert!(opened[0].ends_with("later.txt"));
            assert_eq!(take_pending_launch_issues().is_none(), cancelled);
        }
    }

    #[test]
    fn bounded_inbox_refuses_the_next_group_without_losing_accepted_launches() {
        use crate::instance::{take_pending_archives, take_pending_launch_issues};
        let _guard = crate::instance::tests::serial();
        let root = tempfile::tempdir().unwrap();
        let profile = root.path();
        let (send, receive) = mpsc::channel();
        let invalid = Request::Open {
            cwd: profile.to_owned(),
            args: vec!["unused.txt".into(); super::super::OPEN_LIMIT + 2],
        };
        let (_primary, first) = claim(profile, invalid, move || send.send(()).unwrap())
            .unwrap()
            .unwrap();
        let mut names = Vec::new();
        for i in 0..16 {
            let name = format!("queued-{i:02}.txt");
            fs::write(profile.join(&name), b"ordinary").unwrap();
            assert!(claim(profile, request(profile, &name), || {})
                .unwrap()
                .is_none());
            names.push(name);
        }
        assert!(matches!(
            claim(profile, request(profile, "not-accepted.txt"), || {}),
            Err(ref error) if error.kind() == ErrorKind::WouldBlock
        ));
        assert!(take_pending_archives().is_empty());
        crate::instance::queue_startup(Some(first));
        for _ in &names {
            receive.recv_timeout(Duration::from_secs(5)).unwrap();
        }
        let entries = take_pending_archives();
        assert_eq!(entries.len(), names.len());
        for (actual, name) in entries.iter().zip(names) {
            assert!(Path::new(actual).ends_with(name));
        }
        let issues = take_pending_launch_issues().unwrap();
        assert!(issues.contains("1024"));
        assert!(!issues.contains("not-accepted"));
    }

    #[test]
    fn handoff_opens_concurrent_unicode_requests_in_the_correct_workspace() {
        use crate::instance::take_pending_archives;
        let _guard = crate::instance::tests::serial();
        let root = tempfile::tempdir().unwrap();
        let profile = root.path();
        let (tx, rx) = mpsc::channel();
        let (primary, _) = claim(profile, request(profile, "initial.zip"), move || {
            tx.send(()).unwrap()
        })
        .unwrap()
        .unwrap();
        let (second, _) = claim(
            &profile.join("different"),
            request(profile, "initial.zip"),
            || panic!("wrong profile"),
        )
        .unwrap()
        .unwrap();
        let _ = take_pending_archives();
        let mut wanted = Vec::new();
        let mut clients = Vec::new();
        for i in 0..4 {
            let name = format!("日常 项目🧊-{i}.zip");
            let path = profile.join(&name);
            fs::write(&path, b"fixture").unwrap();
            wanted
                .push(crate::instance::canonical_archive_path(path.display().to_string()).unwrap());
            let child = Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "instance::handoff::tests::forward_child",
                    "--nocapture",
                ])
                .env("QING_NATIVE_TEST_PROFILE", profile)
                .env_remove("QING_NATIVE_TEST_LAUNCH")
                .env("QING_NATIVE_TEST_FILE", name)
                .stdout(std::process::Stdio::null())
                .spawn()
                .unwrap();
            clients.push(child);
        }
        for mut child in clients {
            assert!(child.wait().unwrap().success());
            rx.recv_timeout(Duration::from_secs(5)).unwrap();
        }
        wanted.sort();
        let mut got = take_pending_archives();
        got.sort();
        assert_eq!(got, wanted);
        assert!(take_pending_archives().is_empty());
        drop((primary, second));
        // A clean shutdown releases the endpoint without a stale lock file.
        let next = claim(profile, request(profile, "other.zip"), || {})
            .unwrap()
            .unwrap();
        drop(next);
    }

    #[test]
    fn shutdown_interrupts_an_unfinished_pipe_read() {
        let root = tempfile::tempdir().unwrap();
        let primary = claim(root.path(), request(root.path(), "a.zip"), || {
            panic!("incomplete packet")
        })
        .unwrap()
        .unwrap();
        let peer = Peer::read(unsafe { GetCurrentProcess() }).unwrap();
        let Endpoint::Client(client) =
            pipe::connect_or_bind(&peer.name(root.path(), Channel::Open)).unwrap()
        else {
            panic!("no listener")
        };
        client.write(&Stop::new().unwrap(), &[4, 0]).unwrap();
        let start = Instant::now();
        drop(primary);
        assert!(start.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn shell_commands_are_never_forwarded_to_the_general_workspace() {
        let root = tempfile::tempdir().unwrap();
        for arg in [
            "--quick-extract",
            "--quick-extract-keep",
            "--extract-here",
            "--smart-extract",
            "--compress-folder",
            "--compress-files",
            "--selection-limit",
            "--register-compression-menus",
            "--unregister-owned-associations",
        ] {
            assert!(request(root.path(), arg).check().is_err());
        }
        assert!(request(Path::new("relative"), "a.zip").check().is_err());
        assert!(request(root.path(), "bad\0name.zip").check().is_err());
    }

    #[test]
    fn forwarded_launch_separates_profile_errors_without_losing_legal_inputs() {
        use crate::instance::{take_pending_archives, take_pending_launch_issues};
        let _guard = crate::instance::tests::serial();
        let root = tempfile::tempdir().unwrap();
        let profile = root.path();
        let peer = Peer::read(unsafe { GetCurrentProcess() }).unwrap();
        assert_ne!(
            peer.namespace(profile, true, Channel::Open),
            peer.namespace(profile, false, Channel::Open)
        );
        assert_ne!(
            peer.namespace(profile, true, Channel::Open),
            peer.namespace(&profile.join("alternate"), true, Channel::Open)
        );
        for name in ["第一份.zip", "第二份.zip"] {
            fs::write(profile.join(name), b"ordinary").unwrap();
        }
        let (send, receive) = mpsc::channel();
        let (_primary, _) = claim(profile, request(profile, "第一份.zip"), move || {
            send.send(()).unwrap()
        })
        .unwrap()
        .unwrap();
        for kind in ["mixed", "limit"] {
            let status = Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "instance::handoff::tests::forward_child",
                    "--nocapture",
                ])
                .env("QING_NATIVE_TEST_PROFILE", profile)
                .env("QING_NATIVE_TEST_FILE", "第一份.zip")
                .env("QING_NATIVE_TEST_LAUNCH", kind)
                .stdout(std::process::Stdio::null())
                .status()
                .unwrap();
            assert!(status.success());
            receive.recv_timeout(Duration::from_secs(5)).unwrap();
            let opened = take_pending_archives();
            let issue = take_pending_launch_issues().unwrap();
            if kind == "mixed" {
                assert_eq!(opened.len(), 2);
                assert!(opened[0].ends_with("第一份.zip") && opened[1].ends_with("第二份.zip"));
                assert!(issue.contains("不存在.zip") && issue.contains("第 3 项"));
            } else {
                assert!(opened.is_empty());
                assert!(issue.contains("1024"));
            }
            assert!(take_pending_launch_issues().is_none());
        }
    }
}

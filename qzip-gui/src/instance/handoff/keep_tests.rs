use super::*;
use crate::instance::{
    queue_startup, take_pending_archives, take_pending_launch_issues,
    take_pending_shell_extractions, tests::serial, QUICK_KEEP, SHELL_LIMIT,
};
use std::{fs, process::Command, time::Duration};

fn keep(profile: &Path, paths: &[&str]) -> Request {
    let mut args = vec!["qing-zip.exe".into(), QUICK_KEEP.into()];
    args.extend(paths.iter().map(|p| p.to_string()));
    Request::new(profile.to_owned(), args).unwrap()
}

#[test]
fn keep_scope_matches_the_installation_logon_elevation_profile_and_isolation() {
    let profile = Path::new(r"C:\sample");
    let peer = Peer {
        image: vec![1],
        logon: (2, 3),
        elevation: 0,
        session: 4,
    };
    let name = |peer: &Peer| peer.namespace(profile, true, Channel::Keep);
    let expected = name(&peer);
    assert_ne!(expected, peer.namespace(profile, false, Channel::Keep));
    assert_ne!(expected, peer.namespace(profile, true, Channel::Open));
    assert_ne!(
        expected,
        peer.namespace(&profile.join("other"), true, Channel::Keep)
    );
    assert_ne!(
        expected,
        name(&Peer {
            image: vec![8],
            ..peer
        })
    );
    let changed = |logon, elevation, session| {
        name(&Peer {
            image: peer.image.clone(),
            logon,
            elevation,
            session,
        })
    };
    assert_ne!(expected, changed((2, 5), 0, 4));
    assert_ne!(expected, changed((2, 3), 1, 4));
    assert_ne!(expected, changed((2, 3), 0, 5));
}

#[test]
fn lost_keep_acknowledgement_is_not_a_second_launch() {
    let root = tempfile::tempdir().unwrap();
    let profile = root.path();
    let peer = Peer::read(unsafe { GetCurrentProcess() }).unwrap();
    let Endpoint::Server(server) =
        pipe::connect_or_bind(&peer.name(profile, Channel::Keep)).unwrap()
    else {
        panic!("expected a private test endpoint")
    };
    let cancel = Arc::new(Stop::new().unwrap());
    let stop = cancel.clone();
    let listener = thread::spawn(move || {
        server.accept(&stop).unwrap();
        let mut header = [0; 4];
        server.read(&stop, &mut header).unwrap();
        let len = u32::from_le_bytes(header) as usize;
        assert!((1..=LIMIT).contains(&len));
        let mut body = vec![0; len];
        server.read(&stop, &mut body).unwrap();
        Request::decode(Channel::Keep, &body).unwrap();
        // The complete request arrived, but no receipt reached the client.
        server.disconnect();
    });
    let result = claim(profile, keep(profile, &["A.7z"]), || {
        panic!("unexpected fallback")
    });
    cancel.signal();
    listener.join().unwrap();
    assert!(matches!(result, Err(e) if e.to_string().contains("未能确认请求是否送达")));
}

#[test]
fn each_window_accepts_only_its_path_layout_and_no_switches() {
    let root = tempfile::tempdir().unwrap();
    let cwd = root.path();
    let quick = keep(cwd, &["一.7z", "--unknown", "二.zip"]);
    let packet = serde_json::to_vec(&quick).unwrap();
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&packet).unwrap(),
        serde_json::json!({"cwd":cwd, "paths":["一.7z", "", "二.zip"]})
    );
    assert!(Request::decode(Channel::Keep, &packet).is_ok());
    assert!(Request::decode(Channel::Open, &packet).is_err());
    let ordinary = serde_json::json!({"cwd":cwd,"args":["app","一.7z"]}).to_string();
    assert!(Request::decode(Channel::Keep, ordinary.as_bytes()).is_err());
    assert!(Request::decode(Channel::Open, ordinary.as_bytes()).is_ok());
    for bad in [
        serde_json::json!({"cwd":cwd,"paths":["一.7z"],"args":["app","一.7z"]}),
        serde_json::json!({"cwd":cwd,"paths":["一.7z"],"keep_initial":false}),
        serde_json::json!({"cwd":cwd,"paths":[QUICK_KEEP,"一.7z"]}),
        serde_json::json!({"cwd":cwd,"paths":["一.7z","--unknown"]}),
        serde_json::json!({"cwd":cwd,"paths":["name\0.zip"]}),
        serde_json::json!({"cwd":"relative","paths":["一.7z"]}),
    ] {
        let packet = bad.to_string();
        for channel in [Channel::Open, Channel::Keep] {
            assert!(Request::decode(channel, packet.as_bytes()).is_err());
        }
    }
    for verb in [
        "--quick-extract",
        "--compress-files",
        "--smart-extract",
        "--extract-here",
    ] {
        let args = vec!["app".into(), verb.into(), "一.7z".into()];
        assert!(Request::new(cwd.into(), args).is_err());
    }
}

#[test]
fn compact_startup_retains_empty_selection_limit_and_partial_errors() {
    let _guard = serial();
    let root = tempfile::tempdir().unwrap();
    let profile = root.path();
    fs::write(profile.join("B.zip"), b"plain").unwrap();
    let (primary, initial) = claim(profile, keep(profile, &[]), || {}).unwrap().unwrap();
    queue_startup(Some(initial));
    assert!(take_pending_launch_issues()
        .unwrap()
        .contains("未收到文件路径"));
    assert!(take_pending_shell_extractions().is_empty());
    drop(primary);
    keep(profile, &["B.zip"; SHELL_LIMIT + 1]).enqueue(Origin::Forwarded);
    assert!(take_pending_launch_issues().unwrap().contains("128"));
    assert!(take_pending_shell_extractions().is_empty());
    let packet = serde_json::to_vec(&keep(profile, &["--unknown", "B.zip"])).unwrap();
    Request::decode(Channel::Keep, &packet)
        .unwrap()
        .enqueue(Origin::Forwarded);
    assert!(take_pending_launch_issues().unwrap().contains("第 1 项"));
    let kept = take_pending_shell_extractions();
    assert_eq!(kept.len(), 1);
    assert!(kept[0].keep_initial && kept[0].path.ends_with("B.zip"));
    assert!(take_pending_archives().is_empty());
}

#[test]
fn keep_turn_precedes_later_processes_without_touching_the_workbench() {
    let _guard = serial();
    let root = tempfile::tempdir().unwrap();
    let profile = root.path();
    for name in ["甲.7z", "乙.zip"] {
        fs::write(profile.join(name), b"ordinary").unwrap();
    }
    let open = Request::new(profile.into(), vec!["app".into()]).unwrap();
    let (workbench, _initial) = claim(profile, open, || panic!("wrong channel"))
        .unwrap()
        .unwrap();
    let (send, done) = mpsc::channel();
    let (primary, first) = claim(profile, keep(profile, &["甲.7z"]), move || {
        send.send(()).unwrap()
    })
    .unwrap()
    .unwrap();
    let (other, _first) = claim(
        &profile.join("different"),
        keep(profile, &["甲.7z"]),
        || panic!("wrong profile"),
    )
    .unwrap()
    .unwrap();
    let deliveries = primary.deliveries();
    for name in ["乙.zip", "甲.7z"] {
        let status = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "instance::handoff::tests::forward_child"])
            .env("QING_NATIVE_TEST_PROFILE", profile)
            .env("QING_NATIVE_TEST_FILE", name)
            .env("QING_NATIVE_TEST_LAUNCH", "keep")
            .stdout(std::process::Stdio::null())
            .status()
            .unwrap();
        assert!(status.success());
    }
    assert!(!deliveries.close_if_idle());
    assert!(done.try_recv().is_err());
    assert!(take_pending_shell_extractions().is_empty());
    queue_startup(Some(first));
    for _ in 0..2 {
        done.recv_timeout(Duration::from_secs(5)).unwrap();
    }
    assert!(!deliveries.close_if_idle());
    deliveries.begin_drain();
    let requests = take_pending_shell_extractions();
    assert_eq!(requests.len(), 2);
    for (request, name) in requests.iter().zip(["甲.7z", "乙.zip"]) {
        assert!(request.quick && request.smart && request.keep_initial);
        let path = Path::new(&request.path);
        assert!(path.ends_with(name));
        assert_eq!(path.parent(), Some(Path::new(&request.dest)));
        assert_eq!(fs::read(path).unwrap(), b"ordinary");
    }
    assert!(take_pending_launch_issues().is_none());
    assert!(take_pending_archives().is_empty());
    assert!(!workbench.deliveries().pending() && !other.deliveries().pending());
    assert!(deliveries.close_if_idle());
    assert!(matches!(claim(profile, keep(profile, &["乙.zip"]), || {}),
        Err(e) if e.kind() == ErrorKind::WouldBlock && e.to_string().contains("一键解压窗口正在退出")
    ));
    drop(primary);
    assert!(claim(profile, keep(profile, &["乙.zip"]), || {})
        .unwrap()
        .is_some());
}

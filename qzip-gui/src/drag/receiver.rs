//! Real CF_HDROP with a private recipient. No cursor, window, clipboard or DoDragDrop.
mod target;

use super::*;
use qzip_core::engine::{listing_revision, EngineOptions};
use std::{
    fs,
    path::Path,
    time::{Duration, Instant},
};
use windows::Win32::{
    System::{
        Com::{DVASPECT_CONTENT, FORMATETC, STGMEDIUM, TYMED_HGLOBAL},
        Ole::{ReleaseStgMedium, CF_HDROP},
    },
    UI::Shell::{DragQueryFileW, HDROP},
};

struct Medium(STGMEDIUM);
impl Drop for Medium {
    fn drop(&mut self) {
        unsafe { ReleaseStgMedium(&mut self.0) }
    }
}

fn file_format() -> FORMATETC {
    FORMATETC {
        cfFormat: CF_HDROP.0,
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
        ..Default::default()
    }
}

fn receive(data: &IDataObject, staging: &Path, target: &Path) {
    let format = file_format();
    assert_eq!(unsafe { data.QueryGetData(&format) }, S_OK);
    let medium = Medium(unsafe { data.GetData(&format) }.unwrap());
    assert_eq!(medium.0.tymed, TYMED_HGLOBAL.0 as u32);
    let hdrop = HDROP(unsafe { medium.0.u.hGlobal }.0);
    assert!(!hdrop.is_invalid());
    assert_eq!(unsafe { DragQueryFileW(hdrop, u32::MAX, None) }, 2);
    let root = staging.canonicalize().unwrap();
    for (index, expected) in ["所选 file.txt", "文件夹"].into_iter().enumerate() {
        let index = index as u32;
        let len = unsafe { DragQueryFileW(hdrop, index, None) };
        assert!((1..=32767).contains(&len));
        let mut wide = vec![0; len as usize + 1];
        assert_eq!(
            unsafe { DragQueryFileW(hdrop, index, Some(&mut wide)) },
            len
        );
        let text = String::from_utf16(&wide[..len as usize]).unwrap();
        let source = PathBuf::from(text).canonicalize().unwrap();
        assert_eq!(source, root.join(expected));
        let to = target.join(expected);
        if index == 0 {
            fs::copy(&source, &to).unwrap();
        } else {
            fs::create_dir(&to).unwrap();
            fs::copy(source.join("inside.txt"), to.join("inside.txt")).unwrap();
        }
    }
}

fn sample(root: &Path) -> Request {
    let selected = root.join("所选 file.txt");
    let directory = root.join("文件夹");
    let extra = root.join("ignored.txt");
    let archive = root.join("items.zip");
    fs::write(&selected, b"first").unwrap();
    fs::create_dir(&directory).unwrap();
    fs::write(directory.join("inside.txt"), b"second").unwrap();
    fs::write(&extra, b"never exported").unwrap();
    let inputs = [selected, directory, extra].map(|p| p.display().to_string());
    qzip_core::zipfmt::create_zip(archive.to_str().unwrap(), &inputs, true).unwrap();
    let file = fs::File::open(&archive).unwrap();
    let revision = listing_revision(&file, &JobControl::new()).unwrap();
    Request {
        operation: "extract".into(),
        path: archive.display().to_string(),
        require_selection: true,
        options: EngineOptions {
            selected: vec!["所选 file.txt".into(), "文件夹".into()],
            reviewed_archive: Some(revision),
            ..Default::default()
        },
        ..Default::default()
    }
}

const TOKEN: &str = "67890123-0000-4000-8000-123456789012";

fn finish(id: u64) -> String {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        assert!(Instant::now() < deadline);
        let state = crate::jobs::wait_operation(id, Some(false)).unwrap();
        if state.status != "running" {
            crate::jobs::forget_operation(id).unwrap();
            return state.status;
        }
    }
}

#[test]
fn controlled_target_receives_the_selected_file_and_directory_only() {
    let _registry = crate::jobs::test_registry_guard();
    let inputs = tempfile::tempdir().unwrap();
    let target = tempfile::tempdir().unwrap();
    let request = sample(inputs.path());
    let before = fs::read(&request.path).unwrap();
    let job = start_with_input(TOKEN.into(), request, || true).unwrap();
    assert_eq!(finish(job), "complete");
    let prep = active(TOKEN).unwrap();
    let staging = prep.directory.path().to_owned();
    {
        let _pin = prep.directory.pin_for_read().unwrap();
        let paths = crate::desktop::checked_export_paths(&staging, prep.paths.clone()).unwrap();
        for outside in [staging.as_path(), inputs.path()] {
            let mut mixed = paths.clone();
            mixed.push(outside.display().to_string());
            assert!(crate::desktop::checked_export_paths(&staging, mixed).is_err());
        }
        unsafe { OleInitialize(None) }.unwrap();
        let _ole = Ole;
        let data = data_object(paths).unwrap();
        assert!(prep.handoff(true).unwrap());
        receive(&data, &staging, target.path());
        assert!(!staging.join("ignored.txt").exists());
        assert_eq!(fs::read_dir(&staging).unwrap().count(), 2);
        // No asynchronous consumer retains the source after this scope.
    }
    remove(TOKEN);
    drop(prep);
    let deadline = Instant::now() + Duration::from_secs(3);
    while staging.exists() {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(fs::read(inputs.path().join("items.zip")).unwrap(), before);
    assert_eq!(fs::read_dir(target.path()).unwrap().count(), 2);
    assert_eq!(
        fs::read(target.path().join("所选 file.txt")).unwrap(),
        b"first"
    );
    assert_eq!(
        fs::read(target.path().join("文件夹/inside.txt")).unwrap(),
        b"second"
    );
}

#[test]
fn stale_selection_rejects_the_entire_gesture() {
    let _registry = crate::jobs::test_registry_guard();
    let inputs = tempfile::tempdir().unwrap();
    let mut incomplete = sample(inputs.path());
    incomplete.options.reviewed_archive = None;
    assert_eq!(
        start_drag_preparation(TOKEN.into(), incomplete).unwrap_err(),
        "无法确认拖出文件的归档版本。"
    );
    let original = tempfile::tempdir().unwrap();
    let request = sample(original.path());
    let replacement = tempfile::tempdir().unwrap();
    let alt = sample(replacement.path());
    fs::rename(&request.path, original.path().join("previous.zip")).unwrap();
    fs::copy(alt.path, &request.path).unwrap();
    let before = fs::read(&request.path).unwrap();
    let job = start_with_input(TOKEN.into(), request, || true).unwrap();
    assert_eq!(finish(job), "failed");
    assert!(active(TOKEN).is_none());
    assert_eq!(fs::read(original.path().join("items.zip")).unwrap(), before);
}

// COM can marshal the completion check back to the current test apartment.
// Pump only this thread's queue while the async consumer is reading.
fn pump_until(done: impl Fn() -> bool) {
    use windows::Win32::UI::WindowsAndMessaging::{
        DispatchMessageW, PeekMessageW, TranslateMessage, MSG, PM_REMOVE,
    };
    let deadline = Instant::now() + Duration::from_secs(8);
    while !done() {
        assert!(
            Instant::now() < deadline,
            "Timed out waiting for a private drop"
        );
        unsafe {
            let mut message = MSG::default();
            while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn private_target_negotiates_copy_and_releases_after_async_read_or_cancel() {
    use windows::Win32::{
        Foundation::POINTL,
        System::Ole::{DROPEFFECT_MOVE, DROPEFFECT_NONE},
    };

    let _registry = crate::jobs::test_registry_guard();
    unsafe { OleInitialize(None) }.unwrap();
    let _apartment = Ole;
    for cancel in [true, false] {
        let inputs = tempfile::tempdir().unwrap();
        let destination = tempfile::tempdir().unwrap();
        let request = sample(inputs.path());
        let before = fs::read(&request.path).unwrap();
        let job = start_with_input(TOKEN.into(), request, || true).unwrap();
        assert_eq!(finish(job), "complete");
        let prep = active(TOKEN).unwrap();
        let staging = prep.directory.path().to_owned();
        let (receiver, delivery) = target::recipient();
        let mut pending = None;
        let accepted = transfer(
            &prep,
            || true,
            |data, source, allowed, returned| {
                assert_eq!(allowed, DROPEFFECT_COPY);
                let point = POINTL { x: 12, y: 24 };
                let released = MODIFIERKEYS_FLAGS(0);
                let mut effect = DROPEFFECT_MOVE;
                // No pointer input is synthesized. Drive only these two
                // apartment-local COM interfaces with the real Shell object.
                unsafe {
                    receiver
                        .DragEnter(data, MK_LBUTTON, point, &mut effect)
                        .unwrap();
                    assert_eq!(effect, DROPEFFECT_NONE);
                    receiver.DragLeave().unwrap();
                    assert!(delivery.take().is_none());

                    effect = allowed;
                    receiver
                        .DragEnter(data, MK_LBUTTON, point, &mut effect)
                        .unwrap();
                    assert_eq!(effect, DROPEFFECT_COPY);
                    assert_eq!(source.QueryContinueDrag(false, MK_LBUTTON), S_OK);
                    receiver.DragOver(MK_LBUTTON, point, &mut effect).unwrap();
                    assert_eq!(effect, DROPEFFECT_COPY);
                    if cancel {
                        receiver.DragLeave().unwrap();
                        return source.QueryContinueDrag(true, MK_LBUTTON);
                    }
                    let result = source.QueryContinueDrag(false, released);
                    assert_eq!(result, DRAGDROP_S_DROP);
                    *returned = allowed;
                    receiver.Drop(data, released, point, returned).unwrap();
                    assert_eq!(*returned, DROPEFFECT_COPY);
                    pending = delivery.take();
                    let (_, operation) = pending.as_ref().unwrap();
                    assert!(operation.InOperation().unwrap().as_bool());
                    result
                }
            },
        )
        .unwrap();
        assert_eq!(accepted, !cancel);
        discard_drag(TOKEN.into()).unwrap();
        drop(prep);
        assert!(active(TOKEN).is_none());
        assert!(delivery.take().is_none());
        assert_eq!(fs::read_dir(destination.path()).unwrap().count(), 0);
        if cancel {
            assert!(pending.is_none());
        } else {
            let (data, operation) = pending.unwrap();
            let started = Instant::now();
            pump_until(|| started.elapsed() >= Duration::from_millis(450));
            assert!(staging.is_dir());
            receive(&data, &staging, destination.path());
            unsafe { operation.EndOperation(S_OK, None, DROPEFFECT_COPY.0) }.unwrap();
            assert_eq!(fs::read_dir(destination.path()).unwrap().count(), 2);
            assert_eq!(
                fs::read(destination.path().join("所选 file.txt")).unwrap(),
                b"first"
            );
            assert_eq!(
                fs::read(destination.path().join("文件夹/inside.txt")).unwrap(),
                b"second"
            );
        }
        pump_until(|| !staging.try_exists().unwrap());
        assert_eq!(fs::read(inputs.path().join("items.zip")).unwrap(), before);
    }
}

#[test]
fn release_while_preparing_shell_items_never_calls_the_receiver() {
    let _registry = crate::jobs::test_registry_guard();
    let inputs = tempfile::tempdir().unwrap();
    let request = sample(inputs.path());
    let before = fs::read(&request.path).unwrap();
    let job = start_with_input(TOKEN.into(), request, || true).unwrap();
    assert_eq!(finish(job), "complete");
    let prep = active(TOKEN).unwrap();
    let staging = prep.directory.path().to_owned();
    let held = std::cell::Cell::new(true);
    let accepted = transfer(
        &prep,
        || held.replace(false),
        |_, _, _, _| panic!("released before the handoff"),
    )
    .unwrap();
    assert!(!accepted);
    discard_drag(TOKEN.into()).unwrap();
    drop(prep);
    pump_until(|| !staging.try_exists().unwrap());
    assert_eq!(fs::read(inputs.path().join("items.zip")).unwrap(), before);
}

// Only a disposable ordinary file and an injected result. No system drag,
// window registration, clipboard access or physical input.
fn prepared_file() -> Preparation {
    let directory = Arc::new(ShellDragDirectory::create().unwrap());
    let path = directory.path().join("未交付.txt");
    fs::write(&path, b"ordinary file").unwrap();
    Preparation {
        token: TOKEN.into(),
        control: JobControl::new(),
        phase: AtomicU8::new(PREPARING),
        ready: AtomicBool::new(true),
        directory,
        paths: vec![path.to_str().unwrap().into()],
    }
}

#[test]
fn refused_drop_is_not_a_user_cancellation() {
    use windows::Win32::System::Ole::{DROPEFFECT_MOVE, DROPEFFECT_NONE};
    for (result, effect) in [
        (DRAGDROP_S_DROP, DROPEFFECT_NONE),
        (DRAGDROP_S_DROP, DROPEFFECT_MOVE),
        (S_OK, DROPEFFECT_COPY),
    ] {
        let prep = prepared_file();
        let root = prep.directory.path().to_owned();
        let answer = transfer(
            &prep,
            || true,
            |_, _, _, out| {
                *out = effect;
                result
            },
        );
        drop(prep);
        assert!(
            answer.is_err(),
            "unexpected acceptance or cancellation: {answer:?}"
        );
        assert!(!root.try_exists().unwrap(), "unused export was retained");
    }
}

#[test]
fn failed_drop_without_a_reader_releases_the_export() {
    use windows::Win32::Foundation::E_FAIL;
    let prep = prepared_file();
    let root = prep.directory.path().to_owned();
    let answer = transfer(
        &prep,
        || true,
        |_, _, _, out| {
            // A failed recipient may leave the proposed effect untouched.
            *out = DROPEFFECT_COPY;
            E_FAIL
        },
    );
    drop(prep);
    assert!(answer.is_err());
    assert!(!root.try_exists().unwrap(), "failed export was retained");
}

#[test]
fn async_reader_survives_a_failed_return_until_end_operation() {
    use windows::{
        core::Interface,
        Win32::{
            Foundation::E_FAIL, System::Ole::DROPEFFECT_NONE, UI::Shell::IDataObjectAsyncCapability,
        },
    };
    unsafe { OleInitialize(None) }.unwrap();
    let _apartment = Ole;
    for (result, effect) in [
        (E_FAIL, DROPEFFECT_NONE),
        (DRAGDROP_S_DROP, DROPEFFECT_NONE),
        (DRAGDROP_S_DROP, DROPEFFECT_COPY),
    ] {
        let prep = prepared_file();
        let root = prep.directory.path().to_owned();
        let mut reading = None;
        let answer = transfer(
            &prep,
            || true,
            |data, _, _, out| {
                let reader = data.cast::<IDataObjectAsyncCapability>().unwrap();
                unsafe { reader.StartOperation(None).unwrap() };
                reading = Some(reader);
                *out = effect;
                result
            },
        );
        drop(prep);
        // Acceptance describes the handoff, never the eventual I/O result.
        if effect == DROPEFFECT_COPY {
            assert_eq!(answer, Ok(true));
        } else {
            assert!(answer.is_err());
        }
        let reader = reading.unwrap();
        let started = Instant::now();
        pump_until(|| started.elapsed() >= Duration::from_millis(250));
        assert_eq!(fs::read(root.join("未交付.txt")).unwrap(), b"ordinary file");
        unsafe {
            reader
                .EndOperation(E_FAIL, None, DROPEFFECT_NONE.0)
                .unwrap()
        };
        pump_until(|| !root.try_exists().unwrap());
    }
}

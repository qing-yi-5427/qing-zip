//! Test-only module compiled in a disposable GPUI copy by build_drop_fixture.py.
//! Runs on its own HWND's STA. The driver never sets a cursor, clipboard or
//! foreground window and never imports a target from another process.
use super::*;
use std::{
    collections::HashMap,
    env, fs,
    mem::ManuallyDrop,
    path::{Component, Path},
    sync::atomic::{AtomicIsize, Ordering},
};
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows::core::Result as WinResult;

static MEDIA: AtomicIsize = AtomicIsize::new(0);

// Use pUnkForRelease to verify storage cleanup on both success and rejection.
// IDropSource here only supplies IUnknown lifetime, never real input.
#[implement(IDropSource)]
struct Owner(HGLOBAL);
impl Drop for Owner {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            let _ = unsafe { GlobalFree(Some(self.0)) };
        }
        MEDIA.fetch_sub(1, Ordering::SeqCst);
    }
}
impl IDropSource_Impl for Owner_Impl {
    fn QueryContinueDrag(&self, _: windows::core::BOOL, _: MODIFIERKEYS_FLAGS) -> HRESULT {
        DRAGDROP_S_CANCEL
    }
    fn GiveFeedback(&self, _: DROPEFFECT) -> HRESULT {
        DRAGDROP_S_USEDEFAULTCURSORS
    }
}

#[implement(IDataObject)]
struct Files(Vec<u8>, u8);
impl IDataObject_Impl for Files_Impl {
    fn QueryGetData(&self, f: *const FORMATETC) -> HRESULT {
        if self.1 != 1
            && unsafe { f.as_ref() }
                .is_some_and(|f| f.cfFormat == CF_HDROP.0 && f.tymed & TYMED_HGLOBAL.0 as u32 != 0)
        {
            S_OK
        } else {
            DV_E_FORMATETC
        }
    }

    fn GetData(&self, f: *const FORMATETC) -> WinResult<STGMEDIUM> {
        self.QueryGetData(f).ok()?;
        if self.1 == 3 {
            return Err(E_FAIL.into());
        }
        let mem = if self.1 == 4 {
            HGLOBAL::default()
        } else {
            unsafe {
                let mem = GlobalAlloc(GMEM_MOVEABLE, self.0.len())?;
                let ptr = GlobalLock(mem);
                if ptr.is_null() {
                    let _ = GlobalFree(Some(mem));
                    return Err(E_OUTOFMEMORY.into());
                }
                std::ptr::copy_nonoverlapping(self.0.as_ptr(), ptr.cast::<u8>(), self.0.len());
                let _ = GlobalUnlock(mem);
                mem
            }
        };
        MEDIA.fetch_add(1, Ordering::SeqCst);
        let owner: IDropSource = Owner(mem).into();
        Ok(STGMEDIUM {
            tymed: TYMED_HGLOBAL.0 as u32,
            u: STGMEDIUM_0 { hGlobal: mem },
            pUnkForRelease: ManuallyDrop::new(Some(owner.cast()?)),
        })
    }

    fn GetDataHere(&self, _: *const FORMATETC, _: *mut STGMEDIUM) -> WinResult<()> {
        Err(E_NOTIMPL.into())
    }
    fn GetCanonicalFormatEtc(&self, _: *const FORMATETC, _: *mut FORMATETC) -> HRESULT {
        E_NOTIMPL
    }
    fn SetData(
        &self,
        _: *const FORMATETC,
        _: *const STGMEDIUM,
        _: windows::core::BOOL,
    ) -> WinResult<()> {
        Err(E_NOTIMPL.into())
    }
    fn EnumFormatEtc(&self, _: u32) -> WinResult<IEnumFORMATETC> {
        Err(E_NOTIMPL.into())
    }
    fn DAdvise(
        &self,
        _: *const FORMATETC,
        _: u32,
        _: windows::core::Ref<'_, IAdviseSink>,
    ) -> WinResult<u32> {
        Err(E_NOTIMPL.into())
    }
    fn DUnadvise(&self, _: u32) -> WinResult<()> {
        Err(E_NOTIMPL.into())
    }
    fn EnumDAdvise(&self) -> WinResult<IEnumSTATDATA> {
        Err(E_NOTIMPL.into())
    }
}

fn profile() -> Option<PathBuf> {
    let profile = env::current_dir().ok()?;
    (env::var("QING_ZIP_ISOLATED").ok()? == "1"
        && PathBuf::from(env::var_os("LOCALAPPDATA")?) == profile.join("local")
        && PathBuf::from(env::var_os("TEMP")?) == profile.join("temp")
        && fs::read(profile.join(".qing-bench")).ok()? == b"isolated-v1")
        .then_some(profile)
}

fn source(mode: u8) -> Option<IDataObject> {
    let profile = profile()?;
    let root = profile.join("inputs");
    let trusted = profile.canonicalize().ok()?.join("inputs");
    if root.canonicalize().ok()? != trusted {
        return None;
    }
    let manifest = profile.join("drop.txt");
    if manifest.canonicalize().ok()? != profile.canonicalize().ok()?.join("drop.txt")
        || manifest.metadata().ok()?.len() > 65536
    {
        return None;
    }
    let mut bytes = vec![0; 20];
    bytes[..4].copy_from_slice(&20u32.to_le_bytes());
    bytes[16] = 1;
    for name in fs::read_to_string(manifest).ok()?.lines() {
        let mut parts = Path::new(name).components();
        if !matches!(parts.next(), Some(Component::Normal(_)))
            || parts.next().is_some()
            || name.contains([':', '/', '\\', '\0'])
        {
            return None;
        }
        let path = root.join(name);
        if path.canonicalize().ok()? != trusted.join(name) {
            return None;
        }
        for unit in path.to_str()?.encode_utf16().chain(Some(0)) {
            bytes.extend_from_slice(&unit.to_le_bytes());
        }
    }
    if bytes.len() == 20 {
        return None;
    }
    if mode == 2 {
        // Deliberately undecodable in memory only. No corresponding file.
        bytes.extend_from_slice(&[0, 0xd8, 0, 0]);
    }
    bytes.extend_from_slice(&[0, 0]);
    Some(Files(bytes, mode).into())
}

thread_local! {
    static LOCAL: RefCell<HashMap<isize, (IDropTarget, Option<IDataObject>)>> = RefCell::new(HashMap::new());
}

pub(super) fn register(hwnd: HWND, target: &IDropTarget) {
    if profile().is_some() {
        LOCAL.with_borrow_mut(|entries| entries.insert(hwnd.0 as isize, (target.clone(), None)));
    }
}
pub(super) fn unregister(hwnd: HWND) {
    LOCAL.with_borrow_mut(|entries| entries.remove(&(hwnd.0 as isize)));
}

pub(super) fn dispatch(hwnd: HWND, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
    let key = hwnd.0 as isize;
    let (target, previous) = LOCAL.with_borrow(|map| map.get(&key).cloned())?;
    let mut effect = DROPEFFECT(((wp.0 >> 8) & 7) as u32);
    let mut cursor = POINT {
        x: lp.0 as u16 as i32,
        y: (lp.0 >> 16) as u16 as i32,
    };
    let mut rect = RECT::default();
    unsafe { GetClientRect(hwnd, &mut rect) }.ok()?;
    if cursor.x >= rect.right || cursor.y >= rect.bottom {
        return None;
    }
    unsafe { ClientToScreen(hwnd, &mut cursor) }.ok().ok()?;
    let position = POINTL {
        x: cursor.x,
        y: cursor.y,
    };
    let mut data = previous;
    match wp.0 & 255 {
        1 => {
            let sample = source((wp.0 >> 16) as u8)?;
            unsafe { target.DragEnter(&sample, MK_LBUTTON, position, &mut effect) }.ok()?;
            data = Some(sample);
        }
        2 => unsafe { target.DragOver(MK_LBUTTON, position, &mut effect) }.ok()?,
        3 => {
            unsafe { target.DragLeave() }.ok()?;
            data = None;
            effect = DROPEFFECT_NONE;
        }
        4 => unsafe { target.Drop(&data.take()?, MODIFIERKEYS_FLAGS(0), position, &mut effect) }
            .ok()?,
        _ => return None,
    }
    LOCAL.with_borrow_mut(|map| {
        if let Some(entry) = map.get_mut(&key) {
            entry.1 = data;
        }
    });
    (MEDIA.load(Ordering::SeqCst) == 0).then_some(LRESULT(0x500 + effect.0 as isize))
}

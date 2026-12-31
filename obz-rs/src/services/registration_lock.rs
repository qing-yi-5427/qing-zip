//! Serialize shell registration across the GUI, installer and command line.
//! Use the same user SID and mutex name as previously installed builds.
use std::{
    fmt::Write,
    io,
    marker::PhantomData,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    ptr::{null, null_mut},
    rc::Rc,
};
use windows_sys::Win32::{
    Foundation::{
        ERROR_INSUFFICIENT_BUFFER, WAIT_ABANDONED, WAIT_FAILED, WAIT_OBJECT_0, WAIT_TIMEOUT,
    },
    Security::{GetLengthSid, GetTokenInformation, TokenUser, TOKEN_QUERY, TOKEN_USER},
    System::Threading::{
        CreateMutexW, GetCurrentProcess, OpenProcessToken, ReleaseMutex, WaitForSingleObject,
    },
};

pub struct RegistrationLock {
    handle: OwnedHandle,
    // A Windows mutex must be released by the acquiring thread.
    _thread: PhantomData<Rc<()>>,
}

impl Drop for RegistrationLock {
    fn drop(&mut self) {
        unsafe {
            ReleaseMutex(self.handle.as_raw_handle());
        }
    }
}

fn user_lock_name() -> io::Result<String> {
    let mut raw = null_mut();
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut raw) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let token = unsafe { OwnedHandle::from_raw_handle(raw) };
    let mut needed = 0;
    if unsafe { GetTokenInformation(token.as_raw_handle(), TokenUser, null_mut(), 0, &mut needed) }
        == 0
    {
        let error = io::Error::last_os_error();
        if error.raw_os_error() != Some(ERROR_INSUFFICIENT_BUFFER as i32) {
            return Err(error);
        }
    }
    if (needed as usize) < std::mem::size_of::<TOKEN_USER>() {
        return Err(io::Error::other("账户身份信息不完整"));
    }
    let mut words = vec![0usize; (needed as usize).div_ceil(std::mem::size_of::<usize>())];
    if unsafe {
        GetTokenInformation(
            token.as_raw_handle(),
            TokenUser,
            words.as_mut_ptr().cast(),
            needed,
            &mut needed,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    // TOKEN_USER and its SID remain in the aligned token buffer throughout
    // formatting. Never put the account name or a path in the lock name.
    let sid = unsafe { (*words.as_ptr().cast::<TOKEN_USER>()).User.Sid };
    let bytes = unsafe { std::slice::from_raw_parts(sid.cast::<u8>(), GetLengthSid(sid) as usize) };
    let mut name = String::from(r"Global\qing-zip.registration.v1.");
    for b in bytes {
        write!(name, "{b:02x}").expect("format into String");
    }
    Ok(name)
}

fn acquire(name: &str) -> Result<RegistrationLock, String> {
    let name: Vec<_> = name.encode_utf16().chain(Some(0)).collect();
    let raw = unsafe { CreateMutexW(null(), 0, name.as_ptr()) };
    if raw.is_null() {
        return Err(io::Error::last_os_error().to_string());
    }
    let handle = unsafe { OwnedHandle::from_raw_handle(raw) };
    match unsafe { WaitForSingleObject(raw, 10_000) } {
        WAIT_OBJECT_0 | WAIT_ABANDONED => Ok(RegistrationLock {
            handle,
            _thread: PhantomData,
        }),
        WAIT_TIMEOUT => Err("另一份 qing-zip 正在更改系统注册，请稍后重试".into()),
        WAIT_FAILED => Err(io::Error::last_os_error().to_string()),
        result => Err(format!("注册锁等待失败 ({result})")),
    }
}

pub fn registration_lock() -> Result<RegistrationLock, String> {
    acquire(&user_lock_name().map_err(|e| e.to_string())?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        process::Command,
        time::{Duration, Instant},
    };
    #[test]
    fn locks_coordinate_separate_processes_and_allow_same_thread_reentry() {
        const DIR: &str = "QING_REGISTRATION_MUTEX_FIXTURE";
        const OWNER: &str = "QING_REGISTRATION_MUTEX_PID";
        let name = |owner: &str| format!("{}.test.{owner}", user_lock_name().unwrap());
        if let (Some(dir), Ok(pid)) = (std::env::var_os(DIR), std::env::var(OWNER)) {
            let dir = std::path::PathBuf::from(dir);
            fs::write(dir.join("ready"), b"").unwrap();
            let _lock = acquire(&name(&pid)).unwrap();
            fs::write(dir.join("acquired"), b"").unwrap();
            return;
        }
        let pid = std::process::id().to_string();
        let guard = acquire(&name(&pid)).unwrap();
        drop(acquire(&name(&pid)).unwrap());
        let dir = tempfile::tempdir().unwrap();
        let mut child=Command::new(std::env::current_exe().unwrap())
            .args(["--exact","services::registration_lock::tests::locks_coordinate_separate_processes_and_allow_same_thread_reentry"])
            .env(DIR,dir.path()).env(OWNER,&pid).spawn().unwrap();
        let until = Instant::now() + Duration::from_secs(5);
        while !dir.path().join("ready").exists() {
            assert!(Instant::now() < until);
            std::thread::sleep(Duration::from_millis(10));
        }
        std::thread::sleep(Duration::from_millis(100));
        assert!(!dir.path().join("acquired").exists());
        drop(guard);
        assert!(child.wait().unwrap().success());
        assert!(dir.path().join("acquired").exists());
    }
}

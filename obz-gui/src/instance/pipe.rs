//! One local duplex pipe per application profile. Both endpoints use
//! interruptible overlapped I/O. An idle listener waits on kernel events.
use std::{
    fs::OpenOptions,
    io::{self, ErrorKind},
    os::windows::{
        fs::OpenOptionsExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    time::{Duration, Instant},
};
use windows::{
    core::PCWSTR,
    Win32::{
        Foundation::{
            ERROR_ACCESS_DENIED, ERROR_IO_PENDING, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, HANDLE,
            WAIT_OBJECT_0,
        },
        Storage::FileSystem::{
            ReadFile, WriteFile, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED,
            PIPE_ACCESS_DUPLEX, SECURITY_ANONYMOUS,
        },
        System::{
            Pipes::{
                ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe,
                GetNamedPipeClientProcessId, GetNamedPipeServerProcessId, WaitNamedPipeW,
                PIPE_REJECT_REMOTE_CLIENTS,
            },
            Threading::{
                CreateEventW, SetEvent, WaitForMultipleObjects, WaitForSingleObject, INFINITE,
            },
            IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED},
        },
    },
};

const IO_TIMEOUT_MS: u32 = 4000;
pub(super) fn handle(object: &OwnedHandle) -> HANDLE {
    HANDLE(object.as_raw_handle())
}
fn os_error(error: windows::core::Error) -> io::Error {
    io::Error::other(error.to_string())
}

pub(super) struct Stop(OwnedHandle);
impl Stop {
    pub fn new() -> io::Result<Self> {
        let event = unsafe { CreateEventW(None, true, false, PCWSTR::null()) }.map_err(os_error)?;
        Ok(Self(unsafe { OwnedHandle::from_raw_handle(event.0) }))
    }
    pub fn signal(&self) {
        unsafe {
            let _ = SetEvent(handle(&self.0));
        }
    }
    pub fn signalled(&self) -> bool {
        unsafe { WaitForSingleObject(handle(&self.0), 0) == WAIT_OBJECT_0 }
    }
}

pub(super) struct Pipe(OwnedHandle);
pub(super) enum Endpoint {
    Server(Pipe),
    Client(Pipe),
}

pub(super) fn connect_or_bind(name: &str) -> io::Result<Endpoint> {
    let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
    let until = Instant::now() + Duration::from_millis(IO_TIMEOUT_MS.into());
    loop {
        // No separate lock file or race between "check" and "become primary".
        let server = unsafe {
            CreateNamedPipeW(
                PCWSTR(wide.as_ptr()),
                PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE | FILE_FLAG_OVERLAPPED,
                PIPE_REJECT_REMOTE_CLIENTS,
                1,
                128,
                8192,
                250,
                None,
            )
        };
        if !server.is_invalid() {
            return Ok(Endpoint::Server(Pipe(unsafe {
                OwnedHandle::from_raw_handle(server.0)
            })));
        }
        let error = io::Error::last_os_error();
        if ![
            Some(ERROR_ACCESS_DENIED.0 as i32),
            Some(ERROR_PIPE_BUSY.0 as i32),
        ]
        .contains(&error.raw_os_error())
        {
            return Err(error);
        }
        match OpenOptions::new()
            .read(true)
            .write(true)
            .security_qos_flags(SECURITY_ANONYMOUS.0)
            .custom_flags(FILE_FLAG_OVERLAPPED.0)
            .open(name)
        {
            Ok(file) => return Ok(Endpoint::Client(Pipe(file.into()))),
            Err(e)
                if Instant::now() < until
                    && (e.raw_os_error() == Some(ERROR_PIPE_BUSY.0 as i32)
                        || e.kind() == ErrorKind::NotFound) =>
            unsafe {
                let _ = WaitNamedPipeW(PCWSTR(wide.as_ptr()), 100);
            },
            Err(e) => return Err(e),
        }
    }
}

impl Pipe {
    pub fn peer_pid(&self, peer_is_server: bool) -> io::Result<u32> {
        let mut id = 0;
        unsafe {
            if peer_is_server {
                GetNamedPipeServerProcessId(handle(&self.0), &mut id)
            } else {
                GetNamedPipeClientProcessId(handle(&self.0), &mut id)
            }
        }
        .map_err(os_error)?;
        Ok(id)
    }

    pub fn accept(&self, stop: &Stop) -> io::Result<()> {
        self.io(stop, INFINITE, |pipe, op| unsafe {
            ConnectNamedPipe(pipe, Some(op))
        })
        .map(|_| ())
    }
    pub fn disconnect(&self) {
        unsafe {
            let _ = DisconnectNamedPipe(handle(&self.0));
        }
    }
    pub fn read(&self, stop: &Stop, mut bytes: &mut [u8]) -> io::Result<()> {
        while !bytes.is_empty() {
            let n = self.io(stop, IO_TIMEOUT_MS, |pipe, op| unsafe {
                ReadFile(pipe, Some(bytes), None, Some(op))
            })?;
            if n == 0 {
                return Err(ErrorKind::UnexpectedEof.into());
            }
            bytes = &mut bytes[n..];
        }
        Ok(())
    }
    pub fn write(&self, stop: &Stop, mut bytes: &[u8]) -> io::Result<()> {
        while !bytes.is_empty() {
            let n = self.io(stop, IO_TIMEOUT_MS, |pipe, op| unsafe {
                WriteFile(pipe, Some(bytes), None, Some(op))
            })?;
            if n == 0 {
                return Err(ErrorKind::WriteZero.into());
            }
            bytes = &bytes[n..];
        }
        Ok(())
    }

    fn io(
        &self,
        stop: &Stop,
        timeout: u32,
        start: impl FnOnce(HANDLE, *mut OVERLAPPED) -> windows::core::Result<()>,
    ) -> io::Result<usize> {
        if stop.signalled() {
            return Err(ErrorKind::Interrupted.into());
        }
        let pipe = handle(&self.0);
        let done = Stop::new()?;
        let mut state = OVERLAPPED {
            hEvent: handle(&done.0),
            ..Default::default()
        };
        let op = std::ptr::addr_of_mut!(state);
        let mut count = 0;
        match start(pipe, op) {
            Ok(()) => (),
            Err(e) if timeout == INFINITE && e.code() == ERROR_PIPE_CONNECTED.to_hresult() => {
                return Ok(0)
            }
            Err(e) if e.code() == ERROR_IO_PENDING.to_hresult() => {
                let events = [handle(&done.0), handle(&stop.0)];
                let wait = unsafe { WaitForMultipleObjects(&events, false, timeout) };
                if wait != WAIT_OBJECT_0 {
                    // CancelIoEx only requests cancellation. Wait for completion
                    // before releasing the OVERLAPPED, event or borrowed buffer.
                    unsafe {
                        let _ = CancelIoEx(pipe, Some(op));
                        let _ = GetOverlappedResult(pipe, op, &mut count, true);
                    }
                    return Err(if stop.signalled() {
                        ErrorKind::Interrupted
                    } else {
                        ErrorKind::TimedOut
                    }
                    .into());
                }
            }
            Err(e) => return Err(os_error(e)),
        }
        unsafe { GetOverlappedResult(pipe, op, &mut count, true) }.map_err(os_error)?;
        Ok(count as usize)
    }
}

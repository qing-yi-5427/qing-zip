//! Optional desktop services. These are independent implementations, not recovered
//! Bandisoft code. Operations which persist secrets or modify Explorer integration
//! are exposed through the desktop application and command-line tools.
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

#[derive(Serialize, Deserialize)]
struct VaultEntry {
    id: String,
    label: String,
    password: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    automatic: bool,
}
#[derive(Default, Serialize, Deserialize)]
struct VaultData {
    entries: Vec<VaultEntry>,
}
impl VaultData {
    fn next_id(&self, prefix: &str) -> Result<String, String> {
        let timestamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|_| "system clock unavailable")?
            .as_nanos();
        (0..=u64::MAX)
            .map(|index| format!("{prefix}-{timestamp:x}-{index:x}"))
            .find(|id| self.entries.iter().all(|entry| &entry.id != id))
            .ok_or_else(|| "vault entry ID space exhausted".into())
    }
}
#[derive(Clone, Serialize, Deserialize)]
pub struct VaultLabel {
    pub id: String,
    pub label: String,
}

mod vault_profile;

pub struct Vault {
    path: PathBuf,
}
impl Vault {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, String> {
        let path = path.as_ref().to_path_buf();
        safe_ancestors(&path).map_err(|e|format!("vault open path check: {e}"))?;
        Ok(Self { path })
    }

    pub fn default_path() -> Result<PathBuf, String> {
        let root = PathBuf::from(std::env::var_os("LOCALAPPDATA").ok_or("LOCALAPPDATA unavailable")?);
        vault_profile::check(&root)?;
        Ok(root.join("OpenBandiZip/passwords.dpapi"))
    }
    fn write_lock(&self) -> Result<fs::File, String> {
        let parent = self
            .path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        safe_ancestors(parent).map_err(|e|format!("vault parent check: {e}"))?;
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        let lock_path = self.path.with_extension("lock");
        safe_ancestors(&lock_path).map_err(|e|format!("vault lock path check: {e}"))?;
        let lock = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(lock_path)
            .map_err(|e| format!("vault lock open: {e}"))?;
        lock.lock().map_err(|e| format!("vault lock acquire: {e}"))?;
        Ok(lock)
    }
    fn load(&self) -> Result<VaultData, String> {
        safe_ancestors(&self.path).map_err(|e|format!("vault data path check: {e}"))?;
        let bytes = match fs::read(&self.path) {
            Ok(v) => v,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(VaultData::default()),
            Err(e) => return Err(format!("vault read: {e}")),
        };
        if !bytes.starts_with(b"OBZV1\0") {
            return Err("unrecognized vault format".into());
        }
        let mut plain = protect(&bytes[6..], false)?;
        let value =
            serde_json::from_slice(&plain).map_err(|_| "invalid vault contents".to_string());
        plain.fill(0);
        value
    }
    fn save(&self, data: &VaultData) -> Result<(), String> {
        let mut plain = serde_json::to_vec(data).map_err(|e| e.to_string())?;
        let encrypted = protect(&plain, true);
        plain.fill(0);
        let encrypted = encrypted?;
        let parent = self
            .path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        safe_ancestors(parent).map_err(|e|format!("vault parent check: {e}"))?;
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            let canonical = crate::engine::canonical_input_path(parent, true)
                .map_err(|e|format!("vault parent identity: {e}"))?;
            let pin = fs::File::options().access_mode(0x120089).share_mode(3)
                .custom_flags(0x02200000).open(&canonical)
                .map_err(|e|format!("vault parent pin: {e}"))?;
            let mut temp = crate::private_stage::create_output(&canonical, &pin)
                .map_err(|e|format!("vault private output: {e}"))?;
            temp.as_file().write_all(b"OBZV1\0")
                .and_then(|_|temp.as_file().write_all(&encrypted))
                .map_err(|e|format!("vault encrypted write: {e}"))?;
            temp.as_file().sync_all().map_err(|e|format!("vault encrypted flush: {e}"))?;
            safe_ancestors(&self.path)?;
            let target=canonical.join(self.path.file_name().ok_or("invalid vault filename")?);
            publish_vault(&mut temp, &target, &pin, &mut |temp| temp.commit(&target, true))?;
        }
        #[cfg(not(windows))]
        {
            let mut temp = tempfile::NamedTempFile::new_in(parent).map_err(|e|e.to_string())?;
            temp.write_all(b"OBZV1\0").and_then(|_|temp.write_all(&encrypted)).map_err(|e|e.to_string())?;
            temp.as_file().sync_all().map_err(|e|e.to_string())?;
            safe_ancestors(&self.path)?;
            temp.persist(&self.path).map_err(|e|e.error.to_string())?;
        }
        Ok(())
    }
    pub fn list(&self) -> Result<Vec<VaultLabel>, String> {
        self.list_entries(Some(false))
    }

    pub fn extraction_passwords(&self) -> Result<Vec<VaultLabel>, String> {
        let mut entries = self.list_entries(Some(true))?;
        entries.reverse();
        Ok(entries)
    }

    pub fn password_book_entries(&self) -> Result<Vec<VaultLabel>, String> {
        let mut entries = self.list_entries(None)?;
        entries.reverse();
        Ok(entries)
    }

    fn list_entries(&self, automatic: Option<bool>) -> Result<Vec<VaultLabel>, String> {
        Ok(self
            .load()?
            .entries
            .into_iter()
            .filter(|entry| automatic.is_none_or(|automatic| entry.automatic == automatic))
            .map(|e| VaultLabel {
                id: e.id,
                label: e.label,
            })
            .collect())
    }
    pub fn put(&self, id: &str, label: &str, password: &str) -> Result<(), String> {
        if id.is_empty() || id.len() > 256 || label.len() > 1024 || password.len() > 65536 {
            return Err("invalid vault entry size".into());
        }
        let _lock = self.write_lock()?;
        let mut data = self.load()?;
        if data.entries.iter().any(|entry| entry.id == id && entry.automatic) {
            return Err("vault ID already belongs to a saved extraction password".into());
        }
        data.entries.retain(|e| e.id != id);
        data.entries.push(VaultEntry {
            id: id.into(),
            label: label.into(),
            password: password.into(),
            automatic: false,
        });
        self.save(&data)
    }
    pub fn get(&self, id: &str) -> Result<String, String> {
        self.get_entry(id, Some(false))
    }

    pub fn extraction_password(&self, id: &str) -> Result<String, String> {
        self.get_entry(id, Some(true))
    }

    pub fn password_book_password(&self, id: &str) -> Result<String, String> {
        self.get_entry(id, None)
    }

    fn get_entry(&self, id: &str, automatic: Option<bool>) -> Result<String, String> {
        self.load()?
            .entries
            .into_iter()
            .find(|e| e.id == id && automatic.is_none_or(|automatic| e.automatic == automatic))
            .map(|e| e.password)
            .ok_or_else(|| "password entry not found".into())
    }
    pub fn remove(&self, id: &str) -> Result<bool, String> {
        self.remove_entry(id, Some(false))
    }

    pub fn remove_extraction_password(&self, id: &str) -> Result<bool, String> {
        self.remove_entry(id, Some(true))
    }

    pub fn remove_password_book_entry(&self, id: &str) -> Result<bool, String> {
        self.remove_entry(id, None)
    }

    fn remove_entry(&self, id: &str, automatic: Option<bool>) -> Result<bool, String> {
        let _lock = self.write_lock()?;
        let mut data = self.load()?;
        let before = data.entries.len();
        data.entries.retain(|e| e.id != id || automatic.is_some_and(|automatic| e.automatic != automatic));
        if data.entries.len() == before {
            return Ok(false);
        }
        self.save(&data)?;
        Ok(true)
    }

    pub fn save_password_book_entry(&self, label: &str, password: &str) -> Result<VaultLabel, String> {
        let label = label.trim();
        let label = if label.is_empty() { "未命名密码" } else { label };
        if label.len() > 1024 || password.is_empty() || password.len() > 65536 {
            return Err("invalid vault entry size".into());
        }
        let _lock = self.write_lock()?;
        let mut data = self.load()?;
        if let Some(entry) = data.entries.iter().find(|entry| entry.label == label && entry.password == password) {
            return Ok(VaultLabel {
                id: entry.id.clone(),
                label: entry.label.clone(),
            });
        }
        let id = data.next_id("manual")?;
        data.entries.push(VaultEntry {
            id: id.clone(),
            label: label.into(),
            password: password.into(),
            automatic: false,
        });
        self.save(&data)?;
        Ok(VaultLabel { id, label: label.into() })
    }

    pub fn remember_extraction_passwords<'a>(
        &self,
        passwords: impl IntoIterator<Item = (&'a str, &'a str)>,
    ) -> Result<(), String> {
        let _lock = self.write_lock()?;
        let mut data = self.load()?;
        let before = data.entries.len();
        for (label, password) in passwords {
            if password.is_empty() || password.len() > 65536
                || data.entries.iter().any(|entry| entry.password == password)
            {
                continue;
            }
            let id = data.next_id("extract")?;
            data.entries.push(VaultEntry {
                id,
                label: if label.is_empty() { "解压密码".into() } else { label.chars().take(256).collect() },
                password: password.into(),
                automatic: true,
            });
        }
        if data.entries.len() != before {
            self.save(&data)?;
        }
        Ok(())
    }
}

// Vault-only publication retry. Do not retry arbitrary archive commits or weaken
// their checks. The DELETE-authorized target identity/attributes/DACL,
// and the pinned parent must remain unchanged between attempts.
// This retains the original cooperating .lock protocol; it does not promise a
// compare-and-swap against external writers that bypass that lock after checks.
#[cfg(windows)]
struct VaultObject {
    identity: [u32; 7],
    attributes: u32,
    security: Vec<u8>,
}
#[cfg(windows)]
impl VaultObject {
    fn inspect(file: fs::File) -> Result<Self, String> {
        use std::os::windows::io::AsRawHandle;
        type Handle = *mut std::ffi::c_void;
        #[link(name="kernel32")]
        extern "system" {fn GetFileInformationByHandle(h:Handle,p:*mut u32)->i32;}
        #[link(name="advapi32")]
        extern "system" {fn GetKernelObjectSecurity(h:Handle,info:u32,p:*mut u8,len:u32,needed:*mut u32)->i32;}
        let mut info=[0u32;13];
        if unsafe{GetFileInformationByHandle(file.as_raw_handle(),info.as_mut_ptr())}==0{return Err(format!("vault object identity: {}",std::io::Error::last_os_error()));}
        if info[0]&0x400!=0{return Err("linked vault object is not permitted".into());}
        let mut needed=0;
        unsafe{GetKernelObjectSecurity(file.as_raw_handle(),7,std::ptr::null_mut(),0,&mut needed);}
        if needed==0||needed>1024*1024{return Err("invalid vault security descriptor size".into());}
        let mut security=vec![0;needed as usize];
        if unsafe{GetKernelObjectSecurity(file.as_raw_handle(),7,security.as_mut_ptr(),needed,&mut needed)}==0{return Err(format!("vault object security: {}",std::io::Error::last_os_error()));}
        security.truncate(needed as usize);
        Ok(Self{identity:[info[7],info[11],info[12],info[5],info[6],info[8],info[9]],attributes:info[0],security})
    }
    fn open(path:&Path,directory:bool)->Result<Self,String>{
        use std::os::windows::fs::OpenOptionsExt;
        let file=fs::File::options().access_mode(if directory{0x20080}else{0x30080})
            .share_mode(if directory{3}else{7}).custom_flags(0x02200000).open(path)
            .map_err(|e|format!("vault retry authorization: {e}"))?;
        let object=Self::inspect(file)?;
        if !directory && object.attributes&0x11!=0{return Err("vault destination is read-only or not a regular file".into());}
        Ok(object)
    }
    fn matches(&self,other:&Self)->bool{
        self.identity==other.identity && self.attributes==other.attributes && self.security==other.security
    }
}
#[cfg(windows)]
fn publish_vault(
    temp:&mut crate::private_stage::PrivateOutputFile,target:&Path,parent:&fs::File,
    commit:&mut dyn FnMut(&mut crate::private_stage::PrivateOutputFile)->Result<fs::File,String>,
)->Result<(),String>{
    let parent_before=VaultObject::inspect(parent.try_clone().map_err(|e|e.to_string())?)?;
    let target_before=match fs::symlink_metadata(target){
        Ok(_)=>Some(VaultObject::open(target,false)?),
        Err(e) if e.kind()==std::io::ErrorKind::NotFound=>None,
        Err(e)=>return Err(format!("vault destination inspection: {e}")),
    };
    for attempt in 0..4 {
        match commit(temp){
            Ok(file)=>{drop(file);return Ok(());},
            Err(error)=>{
                // This is specifically the final native rename; permission
                // derivation, stream checks and all other failures propagate.
                if attempt==3 || !error.starts_with("commit private output:") || !error.contains("(os error 5)") || target_before.is_none(){return Err(format!("vault publish: {error}"));}
                std::thread::sleep(Duration::from_millis(10u64<<attempt));
                safe_ancestors(target)?;
                let parent_now=VaultObject::open(target.parent().ok_or("invalid vault parent")?,true)?;
                let target_now=VaultObject::open(target,false)?;
                let expected=target_before.as_ref().unwrap();
                // Reopen the current name for DELETE authorization and identity.
                // Do not hold that target handle during legacy Windows replace:
                // it deterministically causes ACCESS_DENIED on some filesystems.
                if !parent_before.matches(&parent_now)||!expected.matches(&target_now){return Err("vault destination identity, attributes or permissions changed; not retried".into());}
            }
        }
    }
    unreachable!()
}

fn safe_ancestors(path: &Path) -> Result<(), String> {
    for path in path.ancestors().filter(|p| !p.as_os_str().is_empty()) {
        match fs::symlink_metadata(path) {
            Ok(m) => {
                let mut linked = m.file_type().is_symlink();
                #[cfg(windows)]
                {
                    use std::os::windows::fs::MetadataExt;
                    linked |= m.file_attributes() & 0x400 != 0;
                }
                if linked {
                    return Err("linked service output path is not permitted".into());
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.to_string()),
        }
    }
    Ok(())
}

#[cfg(windows)]
pub(crate) fn protect(input: &[u8], encrypt: bool) -> Result<Vec<u8>, String> {
    #[repr(C)]
    struct Blob {
        len: u32,
        data: *mut u8,
    }
    #[link(name = "Crypt32")]
    extern "system" {
        fn CryptProtectData(
            input: *const Blob,
            description: *const u16,
            entropy: *const Blob,
            reserved: *mut std::ffi::c_void,
            prompt: *mut std::ffi::c_void,
            flags: u32,
            output: *mut Blob,
        ) -> i32;
        fn CryptUnprotectData(
            input: *const Blob,
            description: *mut *mut u16,
            entropy: *const Blob,
            reserved: *mut std::ffi::c_void,
            prompt: *mut std::ffi::c_void,
            flags: u32,
            output: *mut Blob,
        ) -> i32;
    }
    #[link(name = "Kernel32")]
    extern "system" {
        fn LocalFree(memory: *mut std::ffi::c_void) -> *mut std::ffi::c_void;
    }
    let len = u32::try_from(input.len()).map_err(|_| "vault too large")?;
    let source = Blob {
        len,
        data: input.as_ptr() as *mut u8,
    };
    let mut output = Blob {
        len: 0,
        data: std::ptr::null_mut(),
    };
    // UI_FORBIDDEN; no LOCAL_MACHINE flag: protected to the current Windows user.
    let ok = unsafe {
        if encrypt {
            CryptProtectData(
                &source,
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                1,
                &mut output,
            )
        } else {
            CryptUnprotectData(
                &source,
                std::ptr::null_mut(),
                std::ptr::null(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                1,
                &mut output,
            )
        }
    };
    if ok == 0 {
        return Err(format!(
            "Windows DPAPI failed: {}",
            std::io::Error::last_os_error()
        ));
    }
    let result = unsafe { std::slice::from_raw_parts(output.data, output.len as usize).to_vec() };
    unsafe {
        for i in 0..output.len as usize {
            std::ptr::write_volatile(output.data.add(i), 0);
        }
        LocalFree(output.data.cast());
    }
    Ok(result)
}
#[cfg(not(windows))]
fn protect(_: &[u8], _: bool) -> Result<Vec<u8>, String> {
    Err("password vault requires Windows DPAPI".into())
}

mod repair_control;
// Retain the existing public spelling for callers built against ZIP repair.
pub use crate::engine::REPAIR_PUBLISHING as ZIP_REPAIR_PUBLISHING;
use repair_control::Work as RepairWork;

#[derive(Serialize, Deserialize)]
pub struct RepairReport {
    pub recovered: Vec<String>,
    pub skipped: Vec<String>,
    pub output: String,
    pub complete: bool,
}

// PKWARE APPNOTE 6.3.10, sections 4.3.9 and 4.5.3. These readers do not
// depend on a surviving central directory. No data is published until verified.
fn repair_crc(state: u32, bytes: &[u8]) -> u32 {
    const fn table() -> [u32; 256] {
        let mut out = [0; 256];
        let mut i = 0;
        while i < 256 {
            let mut c = i as u32;
            let mut j = 0;
            while j < 8 {
                c = if c & 1 != 0 {
                    0xedb88320 ^ (c >> 1)
                } else {
                    c >> 1
                };
                j += 1;
            }
            out[i] = c;
            i += 1;
        }
        out
    }
    const TABLE: [u32; 256] = table();
    bytes.iter().fold(state, |c, b| {
        TABLE[((c ^ *b as u32) & 255) as usize] ^ (c >> 8)
    })
}
/// Return exact compressed bytes consumed, uncompressed length, and CRC without
/// allocating the uncompressed file. StreamEnd is required, never merely EOF.
fn repair_inflate(data: &[u8], limit: u64, work: &mut RepairWork<'_>) -> Result<(usize, u64, u32), String> {
    use miniz_oxide::{
        inflate::stream::{inflate, InflateState},
        DataFormat, MZFlush, MZStatus,
    };
    let mut state = InflateState::new_boxed(DataFormat::Raw);
    let mut input = 0;
    let mut output = 0u64;
    let mut crc = u32::MAX;
    let mut chunk = [0u8; 65536];
    loop {
        work.control.check()?;
        let available = usize::try_from(limit.saturating_sub(output).saturating_add(1))
            .unwrap_or(usize::MAX)
            .min(chunk.len());
        let result = inflate(
            &mut state,
            &data[input..],
            &mut chunk[..available],
            MZFlush::None,
        );
        work.charge((result.bytes_consumed + result.bytes_written) as u64)?;
        input += result.bytes_consumed;
        output = output
            .checked_add(result.bytes_written as u64)
            .filter(|n| *n <= limit)
            .ok_or("repair output exceeds byte limit")?;
        crc = repair_crc(crc, &chunk[..result.bytes_written]);
        match result.status {
            Ok(MZStatus::StreamEnd) => return Ok((input, output, !crc)),
            Ok(_) => {}
            Err(_) => return Err("invalid or truncated deflate stream".into()),
        }
        if result.bytes_consumed == 0 && result.bytes_written == 0 {
            return Err("deflate stream made no progress".into());
        }
    }
}
fn repair_descriptor(data: &[u8], zip64: bool, crc: u32, packed: u64, size: u64) -> Option<usize> {
    // CRC can itself equal the optional marker; test both layouts.
    for prefix in [4, 0] {
        if prefix == 4 && !data.starts_with(b"PK\x07\x08") {
            continue;
        }
        let count = if zip64 { 20 } else { 12 };
        let Some(d) = data.get(prefix..prefix + count) else {
            continue;
        };
        if u32::from_le_bytes(d[..4].try_into().ok()?) != crc {
            continue;
        }
        let (p, s) = if zip64 {
            (
                u64::from_le_bytes(d[4..12].try_into().ok()?),
                u64::from_le_bytes(d[12..20].try_into().ok()?),
            )
        } else {
            (
                u32::from_le_bytes(d[4..8].try_into().ok()?) as u64,
                u32::from_le_bytes(d[8..12].try_into().ok()?) as u64,
            )
        };
        if p == packed && s == size {
            return Some(prefix + count);
        }
    }
    None
}
fn repair_boundary(data: &[u8]) -> bool {
    data.is_empty()
        || [
            b"PK\x03\x04",
            b"PK\x01\x02",
            b"PK\x05\x06",
            b"PK\x06\x06",
            b"PK\x06\x07",
        ]
        .iter()
        .any(|s| data.starts_with(*s))
}
fn repair_stored_descriptor(
    data: &[u8],
    original: &[u8],
    packed_prefix: u64,
    zip64: bool,
    limit: u64,
    work: &mut RepairWork<'_>,
) -> Result<(usize, u64, u32, usize), String> {
    let mut crc = u32::MAX;
    for length in 0..=data.len().min(usize::try_from(limit).unwrap_or(usize::MAX)) {
        repair_control::check_scan(work.control, length)?;
        work.charge(1)?;
        if let Some(n) = repair_descriptor(
            &original[length..],
            zip64,
            !crc,
            length as u64 + packed_prefix,
            length as u64,
        ) {
            if repair_boundary(&original[length + n..]) {
                return Ok((length, length as u64, !crc, n));
            }
        }
        if length < data.len() {
            crc = repair_crc(crc, &data[length..length + 1]);
        }
    }
    Err("no CRC-valid bounded Store data descriptor".into())
}
/// UTF-8 flag is authoritative. Otherwise use a CRC-bound Unicode Path extra
/// field if present, then explicit codepage or ZIP's CP437 legacy default.
fn repair_filename(
    raw: &[u8],
    flags: u16,
    extra: &[u8],
    codepage: Option<u32>,
) -> Result<String, String> {
    if flags & 0x800 != 0 {
        return std::str::from_utf8(raw)
            .map(str::to_owned)
            .map_err(|_| "invalid UTF-8 flagged ZIP filename".into());
    }
    let mut fields = crate::util::Reader::new(extra);
    let mut unicode = None;
    while fields.bytes_left() > 0 {
        let tag = fields.u16()?;
        let n = fields.u16()? as usize;
        let value = fields.read(n)?;
        if tag == 0x7075
            && value.len() >= 5
            && value[0] == 1
            && u32::from_le_bytes(value[1..5].try_into().unwrap()) == crate::util::crc32(raw)
        {
            let name =
                std::str::from_utf8(&value[5..]).map_err(|_| "invalid Unicode ZIP path extra")?;
            if unicode.as_deref().is_some_and(|previous| previous != name) {
                return Err("conflicting Unicode ZIP path extras".into());
            }
            unicode = Some(name.to_owned());
        }
    }
    if let Some(name) = unicode {
        return Ok(name);
    }
    let cp = codepage.unwrap_or(437);
    if cp == 65001 {
        return std::str::from_utf8(raw)
            .map(str::to_owned)
            .map_err(|_| "invalid UTF-8 ZIP filename".into());
    }
    #[cfg(windows)]
    {
        #[link(name = "Kernel32")]
        extern "system" {
            fn MultiByteToWideChar(
                cp: u32,
                flags: u32,
                src: *const u8,
                n: i32,
                dest: *mut u16,
                capacity: i32,
            ) -> i32;
        }
        if cp == 0 || cp == 1 || cp == 2 || cp == 3 {
            return Err(
                "repair codepage must be an explicit numeric encoding (e.g. 437,936,65001)".into(),
            );
        }
        let n = i32::try_from(raw.len()).map_err(|_| "ZIP filename too long")?;
        let count = unsafe { MultiByteToWideChar(cp, 8, raw.as_ptr(), n, std::ptr::null_mut(), 0) };
        if count == 0 {
            return Err(format!("invalid ZIP filename for codepage {cp}"));
        }
        let mut wide = vec![0u16; count as usize];
        let actual =
            unsafe { MultiByteToWideChar(cp, 8, raw.as_ptr(), n, wide.as_mut_ptr(), count) };
        if actual != count {
            return Err("ZIP filename conversion failed".into());
        }
        String::from_utf16(&wide).map_err(|_| "invalid decoded ZIP filename".into())
    }
    #[cfg(not(windows))]
    {
        if raw.is_ascii() {
            Ok(String::from_utf8(raw.to_vec()).unwrap())
        } else {
            Err(format!("legacy codepage {cp} repair requires Windows"))
        }
    }
}
fn repair_single_zip(
    local_prefix: &[u8],
    payload: &[u8],
    h: &[u8],
    name: &[u8],
    extra: &[u8],
    packed: u64,
    size: u64,
    crc: u32,
) -> Result<Vec<u8>, String> {
    let local_len = local_prefix.len().checked_add(payload.len()).ok_or("repair candidate too large")?;
    if local_len >= u32::MAX as usize || packed >= u32::MAX as u64 || size >= u32::MAX as u64 {
        return Err("repair candidate exceeds classic output bound".into());
    }
    let length = 46 + name.len() + extra.len();
    let capacity = local_len.checked_add(length + 22).ok_or("repair candidate too large")?;
    let mut output = Vec::new();
    output.try_reserve_exact(capacity).map_err(|e| e.to_string())?;
    output.extend_from_slice(local_prefix);
    output.extend_from_slice(payload);
    let offset = local_len as u32;
    let mut c = vec![0u8; 46];
    c[..4].copy_from_slice(b"PK\x01\x02");
    c[4..6].copy_from_slice(&20u16.to_le_bytes());
    c[6..30].copy_from_slice(&h[4..28]);
    c[16..20].copy_from_slice(&crc.to_le_bytes());
    c[20..24].copy_from_slice(&(packed as u32).to_le_bytes());
    c[24..28].copy_from_slice(&(size as u32).to_le_bytes());
    c[30..32].copy_from_slice(&(extra.len() as u16).to_le_bytes());
    output.extend_from_slice(&c);
    output.extend_from_slice(name);
    output.extend_from_slice(extra);
    output.extend_from_slice(b"PK\x05\x06");
    output.extend_from_slice(&[0; 4]);
    output.extend_from_slice(&1u16.to_le_bytes());
    output.extend_from_slice(&1u16.to_le_bytes());
    output.extend_from_slice(&(length as u32).to_le_bytes());
    output.extend_from_slice(&offset.to_le_bytes());
    output.extend_from_slice(&[0; 2]);
    Ok(output)
}
fn repair_verify_aes(
    candidate: Vec<u8>,
    password: &str,
    size: u64,
    crc: u32,
    version: u16,
    work: &mut RepairWork<'_>,
) -> Result<(), String> {
    work.control.check()?;
    work.charge(candidate.len() as u64)?;
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(candidate))
        .map_err(|e| format!("AES candidate rejected: {e}"))?;
    let mut member = archive
        .by_index_decrypt(0, password.as_bytes())
        .map_err(|_| "AES password or metadata mismatch")?;
    let mut buffer = RepairSecret(vec![0u8; 65536]);
    let mut actual = 0u64;
    let mut actual_crc = u32::MAX;
    loop {
        work.control.check()?;
        let available = usize::try_from(size.saturating_sub(actual).saturating_add(1))
            .unwrap_or(usize::MAX)
            .min(buffer.0.len());
        let n = member
            .read(&mut buffer.0[..available])
            .map_err(|_| "AES authentication, CRC, or compressed data verification failed")?;
        if n == 0 {
            break;
        }
        work.charge(n as u64)?;
        actual = actual
            .checked_add(n as u64)
            .filter(|n| *n <= size)
            .ok_or("AES output exceeds declared limit")?;
        actual_crc = repair_crc(actual_crc, &buffer.0[..n]);
    }
    // zip 9.1 finalizes the AES reader at decompressor EOF, including any
    // unread ciphertext, before returning EOF. AE-2 mandates CRC=0 and uses MAC.
    if actual != size || (version == 1 && (!actual_crc) != crc) {
        return Err("AES size or CRC mismatch".into());
    }
    Ok(())
}
fn repair_aes(
    local_prefix: &[u8],
    h: &[u8],
    name: &[u8],
    extra: &[u8],
    payload: &[u8],
    zip64: bool,
    descriptor: bool,
    packed: u64,
    size: u64,
    crc: u32,
    limit: u64,
    password: &str,
    work: &mut RepairWork<'_>,
) -> Result<(usize, u64, u32, usize), String> {
    let mut extras = crate::util::Reader::new(extra);
    let mut version = None;
    while extras.bytes_left() > 0 {
        let tag = extras.u16()?;
        let n = extras.u16()? as usize;
        let value = extras.read(n)?;
        if tag == 0x9901 {
            if version.is_some()
                || value.len() != 7
                || &value[2..4] != b"AE"
                || !matches!(value[4], 1..=3)
            {
                return Err("invalid AES extra field".into());
            }
            let v = u16::from_le_bytes(value[..2].try_into().unwrap());
            let method = u16::from_le_bytes(value[5..7].try_into().unwrap());
            if !matches!(v, 1 | 2) || !matches!(method, 0 | 8) {
                return Err("unsupported AES version or compression method".into());
            }
            version = Some(v);
        }
    }
    let version = version.ok_or("missing AES metadata")?;
    if descriptor {
        work.charge(payload.len() as u64)?;
    }
    let control = work.control;
    let mut verify =
        |length: usize, size: u64, crc: u32, descriptor_len: usize| -> Result<(), String> {
            if size > limit {
                return Err("AES output exceeds repair byte limit".into());
            }
            if version == 2 && crc != 0 {
                return Err("AE-2 CRC must be zero".into());
            }
            let data = payload
                .get(..length + descriptor_len)
                .ok_or("truncated AES payload")?;
            control.check()?;
            let candidate = repair_single_zip(local_prefix, data, h, name, extra, length as u64, size, crc)?;
            repair_verify_aes(candidate, password, size, crc, version, work)
        };
    if !descriptor {
        let length = usize::try_from(packed).map_err(|_| "packed size overflow")?;
        verify(length, size, crc, 0)?;
        return Ok((length, size, crc, 0));
    }
    let mut trials = 0;
    // AES ciphertext has no self-delimiting compression boundary. Only consider
    // descriptors whose packed length matches their exact position, then require
    // full password+MAC+size verification before accepting a candidate.
    for length in 20..payload.len() {
        repair_control::check_scan(control, length)?;
        for prefix in [4, 0] {
            if prefix == 4 && !payload[length..].starts_with(b"PK\x07\x08") {
                continue;
            }
            let width = if zip64 { 20 } else { 12 };
            let Some(d) = payload.get(length + prefix..length + prefix + width) else {
                continue;
            };
            let candidate_crc = u32::from_le_bytes(d[..4].try_into().unwrap());
            let (p, s) = if zip64 {
                (
                    u64::from_le_bytes(d[4..12].try_into().unwrap()),
                    u64::from_le_bytes(d[12..20].try_into().unwrap()),
                )
            } else {
                (
                    u32::from_le_bytes(d[4..8].try_into().unwrap()) as u64,
                    u32::from_le_bytes(d[8..12].try_into().unwrap()) as u64,
                )
            };
            if p != length as u64
                || s > limit
                || !repair_boundary(&payload[length + prefix + width..])
            {
                continue;
            }
            trials += 1;
            if trials > 64 {
                return Err("AES descriptor candidate limit exceeded".into());
            }
            let valid = verify(length, s, candidate_crc, prefix + width).is_ok();
            control.check()?;
            if valid {
                return Ok((length, s, candidate_crc, prefix + width));
            }
        }
    }
    Err("no authenticated AES data descriptor".into())
}
// Traditional PKZIP encryption per APPNOTE 6.1. CRC/size validation below
// is mandatory: the single-byte password header check alone is not sufficient.
struct RepairSecret(Vec<u8>);
impl Drop for RepairSecret {
    fn drop(&mut self) {
        self.0.fill(0);
    }
}
fn repair_zipcrypto(
    data: &[u8],
    password: &str,
    check_byte: u8,
    work: &mut RepairWork<'_>,
) -> Result<RepairSecret, String> {
    if data.len() < 12 {
        return Err("truncated ZipCrypto header".into());
    }
    work.control.check()?;
    work.charge(data.len() as u64)?;
    let mut keys = [0x12345678u32, 0x23456789, 0x34567890];
    fn update(keys: &mut [u32; 3], byte: u8) {
        keys[0] = repair_crc(keys[0], &[byte]);
        keys[1] = keys[1]
            .wrapping_add(keys[0] & 255)
            .wrapping_mul(134775813)
            .wrapping_add(1);
        keys[2] = repair_crc(keys[2], &[(keys[1] >> 24) as u8]);
    }
    for b in password.bytes() {
        update(&mut keys, b);
    }
    let mut output = RepairSecret(Vec::with_capacity(data.len()));
    for (i, &encrypted) in data.iter().enumerate() {
        if let Err(error) = repair_control::check_scan(work.control, i) {
            keys.fill(0);
            return Err(error);
        }
        let t = (keys[2] | 2) & 0xffff;
        let byte = encrypted ^ ((t.wrapping_mul(t ^ 1) >> 8) as u8);
        update(&mut keys, byte);
        output.0.push(byte);
        if i == 11 && byte != check_byte {
            keys.fill(0);
            return Err("ZipCrypto password header mismatch".into());
        }
    }
    keys.fill(0);
    Ok(output)
}
/// Salvage CRC-valid Store/Deflate records, including ZIP64 local sizes and
/// signed/unsigned data descriptors. Output is a new classic ZIP (under 4 GiB
/// and 65535 members); ZIP64 input is supported within that bounded output size.
pub fn repair_zip(input: &str, output: &str, max_bytes: u64) -> Result<RepairReport, String> {
    repair_zip_with_password(input, output, max_bytes, None)
}
/// Password is used only to verify encrypted content; recovered members retain
/// their original encryption. Never logs or stores decrypted payloads.
pub fn repair_zip_with_password(
    input: &str,
    output: &str,
    max_bytes: u64,
    password: Option<&str>,
) -> Result<RepairReport, String> {
    repair_zip_with_options(input, output, max_bytes, password, None)
}
/// Explicit legacy filename codepage; UTF-8 flag and valid Unicode Path extras
/// take precedence. None uses CP437, not the machine's changing OEM locale.
pub fn repair_zip_with_options(
    input: &str,
    output: &str,
    max_bytes: u64,
    password: Option<&str>,
    codepage: Option<u32>,
) -> Result<RepairReport, String> {
    repair_zip_controlled(input, output, max_bytes, password, codepage, &crate::engine::JobControl::new())
}

pub(crate) fn repair_zip_controlled(
    input: &str,
    output: &str,
    max_bytes: u64,
    password: Option<&str>,
    codepage: Option<u32>,
    control: &crate::engine::JobControl,
) -> Result<RepairReport, String> {
    let _policy = crate::machine_policy::native("independent archive service")?;
    let (temp, report) = stage_repair(input, output, max_bytes, password, codepage, control)?;
    repair_control::publish(control, temp, output)?;
    Ok(report)
}

fn stage_repair(
    input: &str,
    output: &str,
    max_bytes: u64,
    password: Option<&str>,
    codepage: Option<u32>,
    control: &crate::engine::JobControl,
) -> Result<(tempfile::NamedTempFile, RepairReport), String> {
    control.check()?;
    control.set("recovering", None, "正在读取 ZIP，原包保持不变。");
    if max_bytes == 0 {
        return Err("repair byte limit must be positive".into());
    }
    let source = fs::File::open(input).map_err(|e| e.to_string())?;
    let source_size = source.metadata().map_err(|e| e.to_string())?.len();
    if source_size > max_bytes {
        return Err("repair input exceeds byte limit".into());
    }
    if Path::new(output).exists() {
        return Err(
            "repair requires a new output path; existing files are never overwritten".into(),
        );
    }
    safe_ancestors(Path::new(output))?;
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(usize::try_from(source_size).map_err(|_| "repair input too large")?)
        .map_err(|e| e.to_string())?;
    repair_control::read(control, source.take(max_bytes.saturating_add(1)), &mut bytes)?;
    if bytes.len() as u64 > max_bytes {
        return Err("repair input exceeds byte limit".into());
    }
    let parent = Path::new(output)
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut temp = tempfile::NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;
    let mut writer = std::io::BufWriter::new(temp.as_file_mut());
    let mut local_size = 0usize;
    let mut central = Vec::new();
    let mut recovered = Vec::new();
    let mut skipped = Vec::new();
    let mut pos = 0;
    let mut unpacked = 0u64;
    let mut names = std::collections::HashSet::new();
    let mut files = std::collections::HashSet::new();
    let mut parents = std::collections::HashSet::new();
    control.check()?;
    control.set("recovering", None, "正在逐项校验 ZIP 记录，原包保持不变。");
    let mut work = RepairWork { control, remaining: max_bytes.saturating_mul(4) };
    let mut candidates = 0;
    while pos + 4 <= bytes.len() {
        repair_control::check_scan(control, pos)?;
        if &bytes[pos..pos + 4] != b"PK\x03\x04" {
            pos += 1;
            continue;
        }
        control.check()?;
        candidates += 1;
        if candidates > 100000 {
            return Err("repair local record candidate limit exceeded".into());
        }
        let record = pos;
        let attempt = (|| -> Result<_, String> {
            let h = bytes.get(pos..pos + 30).ok_or("truncated local header")?;
            let u16at = |i| u16::from_le_bytes([h[i], h[i + 1]]);
            let u32at = |i| u32::from_le_bytes([h[i], h[i + 1], h[i + 2], h[i + 3]]);
            let flags = u16at(6);
            let method = u16at(8);
            let expected_crc = u32at(14);
            let mut packed = u32at(18) as u64;
            let mut size = u32at(22) as u64;
            let name_len = u16at(26) as usize;
            let extra_len = u16at(28) as usize;
            if flags & (64 | 8192) != 0 {
                return Err("strong ZIP encryption repair unsupported".into());
            }
            let encrypted = flags & 1 != 0;
            if encrypted && password.is_none() {
                return Err("encrypted local record requires password-aware repair".into());
            }
            if !matches!(method, 0 | 8 | 99) {
                return Err(format!("compression method {method} unsupported"));
            }
            if method == 99 && !encrypted {
                return Err("AES entry lacks encryption flag".into());
            }
            let start = pos
                .checked_add(30 + name_len + extra_len)
                .ok_or("record overflow")?;
            let extra = bytes
                .get(pos + 30 + name_len..start)
                .ok_or("truncated local extra field")?;
            let raw_name = bytes
                .get(pos + 30..pos + 30 + name_len)
                .ok_or("truncated filename")?;
            let name = repair_filename(raw_name, flags, extra, codepage)?;
            crate::extract::relative_path(&name)?;
            let output_name_len =
                u16::try_from(name.len()).map_err(|_| "UTF-8 ZIP filename too long")?;
            let normalized = name.replace('\\', "/").trim_end_matches('/').to_lowercase();
            if names.contains(&normalized) {
                return Err("duplicate archive name".into());
            }
            for (i, _) in normalized.match_indices('/') {
                if files.contains(&normalized[..i]) {
                    return Err("file/directory name collision".into());
                }
            }
            if !name.ends_with('/') && parents.contains(&normalized) {
                return Err("file/directory name collision".into());
            }
            let mut cursor = crate::util::Reader::new(extra);
            let mut zip64 = false;
            let mut retained_extra = Vec::new();
            while cursor.bytes_left() > 0 {
                let kind = cursor.u16()?;
                let n = cursor.u16()? as usize;
                let value = cursor.read(n)?;
                if kind != 0x7075 {
                    retained_extra.extend_from_slice(&kind.to_le_bytes());
                    retained_extra.extend_from_slice(&(n as u16).to_le_bytes());
                    retained_extra.extend_from_slice(value);
                }
                if kind == 1 {
                    if zip64 {
                        return Err("duplicate ZIP64 extra field".into());
                    }
                    zip64 = true;
                    let mut z = crate::util::Reader::new(value);
                    if size == u32::MAX as u64 {
                        size = z.u64()?;
                    }
                    if packed == u32::MAX as u64 {
                        packed = z.u64()?;
                    }
                }
            }
            if !zip64 && (size == u32::MAX as u64 || packed == u32::MAX as u64) {
                return Err("missing ZIP64 size extra field".into());
            }
            let remaining = max_bytes
                .checked_sub(unpacked)
                .ok_or("repair output exceeds byte limit")?;
            let original_payload = bytes.get(start..).ok_or("truncated content")?;
            let secret;
            let packed_prefix = if encrypted { 12 } else { 0 };
            let payload = if encrypted && method != 99 {
                let encrypted_data = if flags & 8 == 0 {
                    original_payload
                        .get(..usize::try_from(packed).map_err(|_| "packed size overflow")?)
                        .ok_or("truncated encrypted content")?
                } else {
                    original_payload
                };
                secret = repair_zipcrypto(
                    encrypted_data,
                    password.unwrap(),
                    if flags & 8 != 0 {
                        h[11]
                    } else {
                        (expected_crc >> 24) as u8
                    },
                    &mut work,
                )?;
                &secret.0[12..]
            } else {
                original_payload
            };
            let (length, size, crc, descriptor) = if method == 99 {
                repair_aes(
                    &bytes[record..start],
                    h,
                    raw_name,
                    extra,
                    original_payload,
                    zip64,
                    flags & 8 != 0,
                    packed,
                    size,
                    expected_crc,
                    remaining,
                    password.unwrap(),
                    &mut work,
                )?
            } else if flags & 8 != 0 {
                if method == 8 {
                    let (length, size, crc) = repair_inflate(payload, remaining, &mut work)?;
                    let descriptor = repair_descriptor(
                        &original_payload[length + packed_prefix..],
                        zip64,
                        crc,
                        (length + packed_prefix) as u64,
                        size,
                    )
                    .ok_or("missing or mismatched data descriptor")?;
                    (length + packed_prefix, size, crc, descriptor)
                } else {
                    let (length, size, crc, descriptor) = repair_stored_descriptor(
                        payload,
                        &original_payload[packed_prefix..],
                        packed_prefix as u64,
                        zip64,
                        remaining,
                        &mut work,
                    )?;
                    (length + packed_prefix, size, crc, descriptor)
                }
            } else {
                if size > remaining {
                    return Err("repair output exceeds byte limit".into());
                }
                let length = usize::try_from(packed)
                    .map_err(|_| "packed size overflow")?
                    .checked_sub(packed_prefix)
                    .ok_or("truncated encrypted header")?;
                let comp = payload
                    .get(..length)
                    .ok_or("truncated compressed content")?;
                let (consumed, actual, crc) = if method == 8 {
                    repair_inflate(comp, size, &mut work)?
                } else {
                    work.charge(packed)?;
                    (length, length as u64, work.stored_crc(comp)?)
                };
                if consumed != length || actual != size || crc != expected_crc {
                    return Err("size or CRC mismatch".into());
                }
                (length + packed_prefix, size, crc, 0)
            };
            if name.ends_with('/') && size != 0 {
                return Err("directory has nonempty content".into());
            }
            let end = start
                .checked_add(length + descriptor)
                .ok_or("record overflow")?;
            if recovered.len() >= 65534
                || size >= u32::MAX as u64
                || length >= u32::MAX as usize
                || local_size
                    .checked_add(30 + name.len() + retained_extra.len() + length + descriptor)
                    .filter(|n| *n < u32::MAX as usize)
                    .is_none()
            {
                return Err("repaired ZIP exceeds classic ZIP output limit".into());
            }
            let offset = local_size as u32;
            let mut header = h.to_vec();
            header[4..6].copy_from_slice(&20u16.to_le_bytes());
            header[6..8].copy_from_slice(&0x0800u16.to_le_bytes());
            header[14..18].copy_from_slice(&crc.to_le_bytes());
            header[18..22].copy_from_slice(&(length as u32).to_le_bytes());
            header[22..26].copy_from_slice(&(size as u32).to_le_bytes());
            header[26..28].copy_from_slice(&output_name_len.to_le_bytes());
            header[28..30].copy_from_slice(&0u16.to_le_bytes());
            let mut c = vec![0u8; 46];
            c[..4].copy_from_slice(b"PK\x01\x02");
            c[4..6].copy_from_slice(&20u16.to_le_bytes());
            c[6..30].copy_from_slice(&header[4..28]);
            c[42..46].copy_from_slice(&offset.to_le_bytes());
            if encrypted {
                c[6..14].copy_from_slice(&h[4..12]);
                c[8..10].copy_from_slice(&(flags | 0x800).to_le_bytes());
                c[30..32].copy_from_slice(&(retained_extra.len() as u16).to_le_bytes());
            }
            if name.ends_with('/') {
                c[38..42].copy_from_slice(&0x10u32.to_le_bytes());
            } else {
                files.insert(normalized.clone());
            }
            central.extend_from_slice(&c);
            central.extend_from_slice(name.as_bytes());
            if encrypted {
                central.extend_from_slice(&retained_extra);
            }
            for (i, _) in normalized.match_indices('/') {
                parents.insert(normalized[..i].to_owned());
            }
            names.insert(normalized);
            unpacked += size;
            let payload = if encrypted {
                // The original flag 3 and descriptor are needed for ZipCrypto's time check.
                header.copy_from_slice(h);
                header[6..8].copy_from_slice(&(flags | 0x800).to_le_bytes());
                header[26..28].copy_from_slice(&output_name_len.to_le_bytes());
                header[28..30].copy_from_slice(&(retained_extra.len() as u16).to_le_bytes());
                &bytes[start..end]
            } else {
                retained_extra.clear();
                &bytes[start..start + length]
            };
            Ok((end, header, name, retained_extra, payload))
        })();
        match repair_control::checked_record(control, record, attempt, &mut skipped)? {
            Some((end, header, name, extra, payload)) => {
                // A write failure aborts the entire unpublished output. It cannot be
                // skipped like an invalid input record because its destination may be partial.
                for part in [header.as_slice(), name.as_bytes(), &extra, payload] {
                    repair_control::write(control, &mut writer, part)?;
                    local_size += part.len();
                }
                recovered.push(name);
                pos = end;
            }
            None => pos += 4,
        }
        if work.remaining == 0 {
            return Err("repair verification work limit exceeded".into());
        }
    }
    control.check()?;
    if recovered.is_empty() {
        return Err(format!(
            "no CRC-valid recoverable local records ({} candidates rejected)",
            skipped.len()
        ));
    }
    let count = recovered.len() as u16;
    let cd_offset = local_size as u32;
    let cd_size = u32::try_from(central.len()).map_err(|_| "central directory too large")?;
    central.extend_from_slice(b"PK\x05\x06");
    central.extend_from_slice(&[0; 4]);
    central.extend_from_slice(&count.to_le_bytes());
    central.extend_from_slice(&count.to_le_bytes());
    central.extend_from_slice(&cd_size.to_le_bytes());
    central.extend_from_slice(&cd_offset.to_le_bytes());
    central.extend_from_slice(&[0; 2]);
    repair_control::write(control, &mut writer, &central)?;
    writer.flush().map_err(|e| e.to_string())?;
    drop(writer);
    Ok((temp, RepairReport {
        recovered,
        skipped,
        output: output.into(),
        complete: false,
    }))
}

#[derive(Serialize, Deserialize)]
pub struct RecoveryReport {
    pub password: Option<String>,
    pub attempts: usize,
    pub status: String,
}

/// Checks only the explicitly supplied bounded candidate set. The checker must
/// test encrypted content (a nonencrypted archive cannot validate a password).
pub fn recover_password<I, F>(
    candidates: I,
    max_attempts: usize,
    cancel: &AtomicBool,
    mut check: F,
) -> Result<RecoveryReport, String>
where
    I: IntoIterator<Item = String>,
    F: FnMut(&str) -> Result<bool, String>,
{
    if max_attempts == 0 || max_attempts > 1_000_000 {
        return Err("password recovery limit must be 1..=1000000".into());
    }
    let mut attempts = 0;
    for candidate in candidates {
        if cancel.load(Ordering::Relaxed) {
            return Ok(RecoveryReport {
                password: None,
                attempts,
                status: "cancelled".into(),
            });
        }
        if attempts == max_attempts {
            return Ok(RecoveryReport {
                password: None,
                attempts,
                status: "limit_reached".into(),
            });
        }
        attempts += 1;
        if check(&candidate)? {
            return Ok(RecoveryReport {
                password: Some(candidate),
                attempts,
                status: "found".into(),
            });
        }
    }
    Ok(RecoveryReport {
        password: None,
        attempts,
        status: "exhausted".into(),
    })
}

/// Lazy, deterministic character-set search. Work is bounded by max_attempts;
/// the Cartesian product is never materialized in memory.
pub fn recover_charset_password<F>(
    charset: &str,
    min_len: usize,
    max_len: usize,
    max_attempts: usize,
    cancel: &AtomicBool,
    check: F,
) -> Result<RecoveryReport, String>
where
    F: FnMut(&str) -> Result<bool, String>,
{
    let mut chars = Vec::new();
    for c in charset.chars() {
        if c.is_control() {
            return Err("recovery charset cannot contain control characters".into());
        }
        if !chars.contains(&c) {
            chars.push(c);
        }
    }
    if chars.is_empty() || chars.len() > 256 || min_len == 0 || min_len > max_len || max_len > 64 {
        return Err("charset recovery requires 1..256 unique characters and lengths 1..64".into());
    }
    struct Candidates {
        chars: Vec<char>,
        digits: Vec<usize>,
        max: usize,
        finished: bool,
    }
    impl Iterator for Candidates {
        type Item = String;
        fn next(&mut self) -> Option<String> {
            if self.finished {
                return None;
            }
            let word = self.digits.iter().map(|&i| self.chars[i]).collect();
            let mut carry = true;
            for i in (0..self.digits.len()).rev() {
                self.digits[i] += 1;
                if self.digits[i] < self.chars.len() {
                    carry = false;
                    break;
                }
                self.digits[i] = 0;
            }
            if carry {
                if self.digits.len() == self.max {
                    self.finished = true;
                } else {
                    self.digits.push(0);
                }
            }
            Some(word)
        }
    }
    recover_password(
        Candidates {
            chars,
            digits: vec![0; min_len],
            max: max_len,
            finished: false,
        },
        max_attempts,
        cancel,
        check,
    )
}

/// Create an ISO/Joliet image using Windows' IMAPI2 filesystem authoring API.
/// This does not burn a disc, mount an image, or change system configuration.
pub fn create_iso(inputs: &[String], output: &str) -> Result<String, String> {
    create_iso_with_cancel(inputs, output, &AtomicBool::new(false))
}

pub fn create_iso_with_cancel(
    inputs: &[String],
    output: &str,
    cancel: &AtomicBool,
) -> Result<String, String> {
    create_iso_inner(inputs, output, cancel, None)
}

pub(crate) fn create_iso_with_control(
    inputs: &[String],
    output: &str,
    ctl: &crate::engine::JobControl,
) -> Result<String, String> {
    create_iso_inner(inputs, output, &ctl.cancelled, Some(ctl))
}

/// The optional stream writer owns stdout exclusively. Its separate receipt
/// attests to the exact number of IMAPI bytes and their digest. Even a single
/// stray PowerShell line, a diagnostic suffix or a short write rejects the
/// private image before publication.
#[cfg(any(windows, test))]
fn iso_receipt(receipt: &[u8], size: u64) -> Result<[u8; 32], String> {
    if size == 0 || !size.is_multiple_of(2048)
        || receipt.len() != 48 || &receipt[..8] != b"QZISO1OK"
        || receipt[8..16] != size.to_le_bytes()
    {
        return Err("ISO image stream or completion receipt is incomplete".into());
    }
    let mut digest = [0; 32];
    digest.copy_from_slice(&receipt[16..]);
    Ok(digest)
}

fn create_iso_inner(
    inputs: &[String],
    output: &str,
    cancel: &AtomicBool,
    control: Option<&crate::engine::JobControl>,
) -> Result<String, String> {
    // Progress is available even when the caller did not request a digest.
    #[cfg(windows)]
    let capture = control.filter(|ctl| ctl.creation_capture.is_some());
    #[cfg(not(windows))]
    let capture: Option<&crate::engine::JobControl> = None;
    let _policy = crate::machine_policy::native("independent archive service")?;
    if !cfg!(windows) {
        return Err("ISO creation requires Windows IMAPI2FS".into());
    }
    if inputs.is_empty() {
        return Err("ISO inputs cannot be empty".into());
    }
    let output = Path::new(output);
    if output.exists() {
        return Err("ISO output already exists".into());
    }
    safe_ancestors(output)?;
    let parent = output
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    // Keep staging outside the output/source tree so creating an ISO inside an
    // input directory cannot recursively copy the staging directory into itself.
    let temp = tempfile::tempdir().map_err(|e| e.to_string())?;
    if let Some(ctl) = control {
        ctl.set("iso-staging", None, "");
    }
    let staging = temp.path().join("content");
    fs::create_dir(&staging).map_err(|e| e.to_string())?;
    fn copy_input(source: &Path, target: &Path, cancel: &AtomicBool) -> Result<(), String> {
        if cancel.load(Ordering::Relaxed) {
            return Err("operation cancelled".into());
        }
        safe_ancestors(source)?;
        let metadata = fs::symlink_metadata(source).map_err(|e| e.to_string())?;
        if metadata.is_dir() {
            fs::create_dir(target).map_err(|e| e.to_string())?;
            for entry in fs::read_dir(source).map_err(|e| e.to_string())? {
                let entry = entry.map_err(|e| e.to_string())?;
                copy_input(&entry.path(), &target.join(entry.file_name()), cancel)?;
            }
        } else if metadata.is_file() {
            let mut input = fs::File::open(source).map_err(|e| e.to_string())?;
            let mut output = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(target)
                .map_err(|e| e.to_string())?;
            let mut buf = vec![0; 1024 * 1024];
            loop {
                if cancel.load(Ordering::Relaxed) {
                    return Err("operation cancelled".into());
                }
                let n = input.read(&mut buf).map_err(|e| e.to_string())?;
                if n == 0 {
                    break;
                }
                output.write_all(&buf[..n]).map_err(|e| e.to_string())?;
            }
        } else {
            return Err("non-regular ISO input rejected".into());
        }
        Ok(())
    }
    for input in inputs {
        let source = Path::new(input);
        let canonical_source = fs::canonicalize(source).map_err(|e| e.to_string())?;
        if source.is_dir()
            && fs::canonicalize(temp.path())
                .map_err(|e| e.to_string())?
                .starts_with(&canonical_source)
        {
            return Err("ISO source contains the temporary staging directory".into());
        }
        let name = source.file_name().ok_or("ISO input must have a filename")?;
        let name_text = name.to_str().ok_or("ISO filename is not Unicode")?;
        crate::extract::relative_path(name_text)?;
        copy_input(source, &staging.join(name), cancel)?;
    }
    if cancel.load(Ordering::SeqCst) {
        return Err("operation cancelled".into());
    }
    if let Some(ctl) = control {
        ctl.set("iso-image", None, "");
    }
    let script = temp.path().join("create-image.ps1");
    fs::write(&script, include_str!("services_iso.ps1")).map_err(|e| e.to_string())?;
    let (file, image) = tempfile::NamedTempFile::new_in(parent)
        .map_err(|e| e.to_string())?
        .into_parts();
    // In regular mode the helper needs exclusive access by path. In verified
    // mode inherit a clone of this exact file and never reopen it by name.
    let writer = capture.is_some().then_some(file);
    let mut diagnostics = tempfile::tempfile().map_err(|e| e.to_string())?;
    let powershell = PathBuf::from(std::env::var_os("SystemRoot").ok_or("SystemRoot unavailable")?)
        .join("System32/WindowsPowerShell/v1.0/powershell.exe");
    let mut cmd = Command::new(powershell);
    hidden(&mut cmd);
    cmd.args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-File",
        ])
        .arg(&script)
        .arg("-Source")
        .arg(fs::canonicalize(&staging).map_err(|e| e.to_string())?);
    if let Some(file) = &writer {
        cmd.arg("-StreamImage")
            .stdout(Stdio::from(file.try_clone().map_err(|e| e.to_string())?));
    } else {
        cmd.arg("-Output")
            .arg(fs::canonicalize(&image).map_err(|e| e.to_string())?)
            .stdout(Stdio::from(diagnostics.try_clone().map_err(|e| e.to_string())?));
    }
    cmd.stderr(Stdio::from(diagnostics.try_clone().map_err(|e| e.to_string())?));
    let mut child = crate::engine::spawn_archive_process(&mut cmd)
        .map_err(|e| e.to_string())?;
    drop(cmd);
    let started = Instant::now();
    let status = loop {
        let cancelled = cancel.load(Ordering::Relaxed);
        if cancelled || started.elapsed() > Duration::from_secs(3600) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(if cancelled {
                "operation cancelled"
            } else {
                "ISO creation exceeded one hour"
            }.into());
        }
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            break status;
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    use std::io::Seek;
    if !status.success() {
        diagnostics.rewind().map_err(|e| e.to_string())?;
        let mut bytes = Vec::new();
        diagnostics
            .take(8192)
            .read_to_end(&mut bytes)
            .map_err(|e| e.to_string())?;
        return Err(format!(
            "IMAPI ISO creation failed: {}",
            String::from_utf8_lossy(&bytes)
        ));
    }
    if let Some(ctl) = control {
        ctl.set("iso-finalizing", None, "");
    }
    #[cfg(windows)]
    let evidence = if let (Some(file), Some(ctl)) = (&writer, capture) {
        ctl.check()?;
        file.sync_all().map_err(|e| e.to_string())?;
        let size = file.metadata().map_err(|e| e.to_string())?.len();
        diagnostics.rewind().map_err(|e| e.to_string())?;
        let mut receipt = Vec::with_capacity(49);
        diagnostics.take(49).read_to_end(&mut receipt).map_err(|e| e.to_string())?;
        Some((ctl, file, iso_receipt(&receipt, size)?))
    } else {
        None
    };
    safe_ancestors(output)?;
    if cancel.load(Ordering::SeqCst) {
        return Err("operation cancelled".into());
    }
    image
        .persist_noclobber(output)
        .map_err(|e| e.error.to_string())?;
    #[cfg(windows)]
    if let Some((ctl, file, digest)) = evidence {
        crate::engine::created_output::record_digest(output, file, digest, ctl);
    }
    Ok(output.to_string_lossy().into_owned())
}

fn hidden(cmd: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    cmd.stdin(Stdio::null());
}

/// Explorer cannot launch extended-length device paths in a shell command.
fn explorer_executable_path(raw: &str) -> Result<String, String> {
    let path = if let Some(unc) = raw.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{unc}")
    } else { raw.strip_prefix(r"\\?\").unwrap_or(raw).to_owned() };
    if path.contains(['"', '\0', '\r', '\n']) || path.starts_with(r"\\.\") {
        return Err("invalid executable path".into());
    }
    Ok(path)
}

mod open_menu;
#[cfg(windows)]
mod registration_lock;
#[cfg(windows)]
pub use registration_lock::{registration_lock, RegistrationLock};

/// Review-only command representation for existing callers.
pub fn shell_menu_plan(exe: &str) -> Result<Vec<Vec<String>>, String> {
    open_menu::plan(exe)
}

#[cfg(windows)]
pub fn shell_menu_enabled(exe: &str) -> Result<bool, String> {
    open_menu::status(exe)
}

pub fn shell_menu(enable: bool, exe: &str) -> Result<(), String> {
    #[cfg(windows)]
    {open_menu::set(exe,enable)}
    #[cfg(not(windows))]
    {
        let _=(enable,exe);
        Err("Explorer menu integration requires Windows".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn iso_stream_requires_one_exact_receipt_and_the_full_image() {
        let bytes = 4_294_967_296_u64 + 2048;
        let digest = [0xa7; 32];
        let mut receipt = b"QZISO1OK".to_vec();
        receipt.extend_from_slice(&bytes.to_le_bytes());
        receipt.extend_from_slice(&digest);
        assert_eq!(iso_receipt(&receipt, bytes).unwrap(), digest);
        for length in [0, 8, 16, 47] {
            assert!(iso_receipt(&receipt[..length], bytes).is_err());
        }
        for size in [0, 2048, bytes - 2048, bytes - 1, bytes + 1, bytes + 2048] {
            assert!(iso_receipt(&receipt, size).is_err());
        }
        receipt.push(0);
        assert!(iso_receipt(&receipt, bytes).is_err());
        receipt.pop();
        receipt[0] = b'!';
        assert!(iso_receipt(&receipt, bytes).is_err());
    }

    #[cfg(windows)]
    #[test]
    fn vault_roundtrip_never_persists_plaintext() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("vault.dat");
        let vault = Vault::open(&path).unwrap();
        vault
            .put("example", "test", "unique-secret-123中文")
            .unwrap();
        let bytes = fs::read(&path).unwrap();
        assert!(!bytes.windows(13).any(|w| w == b"unique-secret"));
        assert_eq!(vault.get("example").unwrap(), "unique-secret-123中文");
        vault.put("example", "updated", "new-secret").unwrap();
        assert_eq!(vault.list().unwrap().len(), 1);
        assert_eq!(vault.get("example").unwrap(), "new-secret");
        assert!(vault.remove("example").unwrap());
        assert!(vault.get("example").is_err());
    }
    #[cfg(windows)]
    #[test]
    fn extraction_password_book_deduplicates_without_changing_manual_entries() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("vault.dpapi");
        let vault = Vault::open(&path).unwrap();
        vault.put("manual", "手动密码", "manual-secret").unwrap();
        let workers: Vec<_> = (0..4).map(|index| {
            let path = path.clone();
            std::thread::spawn(move || {
                let archive = format!("不同归档-{index}.zip");
                Vault::open(path).unwrap()
                    .remember_extraction_passwords([(archive.as_str(), "fixture-secret")])
                    .unwrap();
            })
        }).collect();
        for worker in workers {
            worker.join().unwrap();
        }
        let first = vault.extraction_passwords().unwrap();
        assert_eq!(first.len(), 1);
        vault.remember_extraction_passwords([(first[0].label.as_str(), "second-secret")]).unwrap();
        let entries = vault.extraction_passwords().unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(vault.extraction_password(&entries[0].id).unwrap(), "second-secret");
        assert_eq!(vault.extraction_password(&entries[1].id).unwrap(), "fixture-secret");
        assert_eq!(first[0].id, entries[1].id);
        assert!(!vault.remove(&entries[1].id).unwrap());
        assert!(!vault.remove_extraction_password("manual").unwrap());
        assert!(vault.put(&entries[1].id, "manual", "replacement").is_err());
        assert!(vault.remove_extraction_password(&entries[1].id).unwrap());
        assert!(vault.extraction_password(&entries[1].id).is_err());
        assert_eq!(vault.list().unwrap().len(), 1);
        assert_eq!(vault.get("manual").unwrap(), "manual-secret");
        let bytes = fs::read(path).unwrap();
        assert!(!bytes.windows(13).any(|part| part == b"second-secret"));
    }
    #[cfg(windows)]
    #[test]
    fn password_book_preserves_legacy_ids_and_exact_passwords() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("vault.dpapi");
        let vault = Vault::open(&path).unwrap();
        vault.put("legacy-manual", "手动密码", "legacy-secret").unwrap();
        vault.remember_extraction_passwords([("archive.zip", "auto-secret")]).unwrap();
        let automatic_id = vault.extraction_passwords().unwrap().remove(0).id;
        let legacy = vault.password_book_entries().unwrap();
        assert_eq!(legacy.iter().map(|entry| entry.id.as_str()).collect::<Vec<_>>(), [automatic_id.as_str(), "legacy-manual"]);

        assert!(vault.save_password_book_entry("label", "").is_err());
        let whitespace = vault.save_password_book_entry("  ", "  ").unwrap();
        assert_eq!(whitespace.label, "未命名密码");
        assert_eq!(vault.password_book_password(&whitespace.id).unwrap(), "  ");
        assert_eq!(vault.save_password_book_entry("", "  ").unwrap().id, whitespace.id);

        let renamed = vault.save_password_book_entry("  新备注  ", "auto-secret").unwrap();
        assert_eq!(renamed.label, "新备注");
        assert_ne!(renamed.id, automatic_id);
        assert_eq!(vault.save_password_book_entry("新备注", "auto-secret").unwrap().id, renamed.id);
        let different = vault.save_password_book_entry("新备注", " auto-secret ").unwrap();
        assert_ne!(different.id, renamed.id);

        vault.remember_extraction_passwords([("duplicate.zip", "legacy-secret")]).unwrap();
        assert_eq!(vault.extraction_passwords().unwrap().len(), 1);
        assert_eq!(vault.password_book_password(&automatic_id).unwrap(), "auto-secret");
        assert_eq!(vault.password_book_password("legacy-manual").unwrap(), "legacy-secret");
        assert!(vault.remove_password_book_entry(&automatic_id).unwrap());
        assert!(vault.remove_password_book_entry("legacy-manual").unwrap());
        assert!(!vault.remove_password_book_entry(&automatic_id).unwrap());
        assert_eq!(vault.password_book_password(&renamed.id).unwrap(), "auto-secret");
        assert_eq!(vault.password_book_password(&different.id).unwrap(), " auto-secret ");
        assert_eq!(vault.password_book_entries().unwrap().len(), 3);
    }

    #[cfg(windows)]
    #[test]
    fn password_book_serializes_concurrent_automatic_and_manual_saves() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("vault.dpapi");
        let workers: Vec<_> = (0..6).map(|index| {
            let path = path.clone();
            std::thread::spawn(move || {
                let vault = Vault::open(path).unwrap();
                if index % 2 == 0 {
                    vault.save_password_book_entry("shared.zip", "same-password").unwrap();
                } else {
                    vault.remember_extraction_passwords([("shared.zip", "same-password")]).unwrap();
                }
            })
        }).collect();
        for worker in workers {
            worker.join().unwrap();
        }
        let vault = Vault::open(path).unwrap();
        let entries = vault.password_book_entries().unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(vault.password_book_password(&entries[0].id).unwrap(), "same-password");
    }

    #[cfg(windows)]
    #[test]
    fn vault_publish_retries_only_unchanged_authorized_target() {
        use std::os::windows::fs::OpenOptionsExt;
        for mode in ["transient", "persistent", "replaced", "readonly", "permissions-changed", "parent-permissions-changed", "other-error"] {
            let root=tempfile::tempdir().unwrap();
            let canonical=crate::engine::canonical_input_path(root.path(),true).unwrap();
            let target=canonical.join("vault.dat");fs::write(&target,b"old encrypted fixture").unwrap();
            let parent=fs::File::options().access_mode(0x120089).share_mode(3).custom_flags(0x02200000).open(&canonical).unwrap();
            let mut temp=crate::private_stage::create_output(&canonical,&parent).unwrap();
            temp.as_file().write_all(b"new encrypted fixture").unwrap();
            if mode=="readonly" {let mut p=fs::metadata(&target).unwrap().permissions();p.set_readonly(true);fs::set_permissions(&target,p).unwrap();}
            let mut calls=0;
            let result=publish_vault(&mut temp,&target,&parent,&mut |temp|{
                calls+=1;
                if mode=="transient"&&calls==2{return temp.commit(&target,true);}
                if mode=="permissions-changed"||mode=="parent-permissions-changed" {
                    use std::os::windows::process::CommandExt;
                    let output=Command::new("icacls.exe").arg(if mode=="permissions-changed"{&target}else{&canonical}).arg("/inheritance:d").creation_flags(0x08000000).output().unwrap();
                    assert!(output.status.success(),"{}",String::from_utf8_lossy(&output.stderr));
                }
                if mode=="replaced" {fs::rename(&target,canonical.join("saved.dat")).unwrap();fs::write(&target,b"competitor").unwrap();}
                Err(if mode=="other-error" {"private output links or streams changed"}else{"commit private output: Access is denied. (os error 5)"}.into())
            });
            if mode=="transient" {assert!(result.is_ok(),"{result:?}");assert_eq!(calls,2);assert_eq!(fs::read(&target).unwrap(),b"new encrypted fixture");}
            else {assert!(result.is_err(),"{mode}");assert_eq!(calls,match mode{"readonly"=>0,"persistent"=>4,_=>1});assert_eq!(fs::read(&target).unwrap(),if mode=="replaced" {b"competitor".as_slice()}else{b"old encrypted fixture".as_slice()});}
            if mode=="readonly" {let mut p=fs::metadata(&target).unwrap().permissions();p.set_readonly(false);fs::set_permissions(&target,p).unwrap();}
            drop(temp);
            assert_eq!(fs::read_dir(&canonical).unwrap().count(),if mode=="replaced"{2}else{1},"{mode}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn concurrent_vault_writes_keep_all_entries() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("vault.dat");
        let workers: Vec<_> = (0..8)
            .map(|i| {
                let path = path.clone();
                std::thread::spawn(move || {
                    Vault::open(path)
                        .unwrap()
                        .put(&format!("entry-{i}"), "test", "secret")
                        .unwrap();
                })
            })
            .collect();
        for worker in workers {
            worker.join().unwrap();
        }
        assert_eq!(Vault::open(path).unwrap().list().unwrap().len(), 8);
    }
    #[test]
    fn repair_truncated_directory_preserves_original() {
        let temp = tempfile::tempdir().unwrap();
        let src = temp.path().join("original.txt");
        fs::write(&src, b"recoverable bytes").unwrap();
        let zip = temp.path().join("damaged.zip");
        crate::zipfmt::create_zip(
            zip.to_str().unwrap(),
            &[src.to_str().unwrap().into()],
            false,
        )
        .unwrap();
        let mut bytes = fs::read(&zip).unwrap();
        let cd = bytes.windows(4).position(|w| w == b"PK\x01\x02").unwrap();
        bytes.truncate(cd);
        fs::write(&zip, &bytes).unwrap();
        let out = temp.path().join("fixed.zip");
        let report = repair_zip(zip.to_str().unwrap(), out.to_str().unwrap(), 1024 * 1024).unwrap();
        assert_eq!(report.recovered, ["original.txt"]);
        assert!(!report.complete);
        assert_eq!(fs::read(&zip).unwrap(), bytes);
        let fixed = fs::read(&out).unwrap();
        let list = crate::zipfmt::read_central_dir(&fixed, 0, fixed.len()).unwrap();
        assert_eq!(
            crate::zipfmt::extract_entry(&fixed, 0, &list[0]).unwrap(),
            b"recoverable bytes"
        );
        assert!(repair_zip(zip.to_str().unwrap(), out.to_str().unwrap(), 1024 * 1024).is_err());
    }
    #[test]
    fn recovery_is_bounded_and_cancellable() {
        let cancelled = AtomicBool::new(false);
        let r = recover_password(["wrong".into(), "correct".into()], 10, &cancelled, |p| {
            Ok(p == "correct")
        })
        .unwrap();
        assert_eq!(r.status, "found");
        assert_eq!(r.attempts, 2);
        let r = recover_password(["a".into(), "b".into()], 1, &cancelled, |_| Ok(false)).unwrap();
        assert_eq!(r.status, "limit_reached");
        assert_eq!(r.attempts, 1);
        let r = recover_password(["a".into()], 5, &cancelled, |_| Ok(false)).unwrap();
        assert_eq!(r.status, "exhausted");
        cancelled.store(true, Ordering::Relaxed);
        let r =
            recover_password(["a".into()], 1, &cancelled, |_| panic!("must not check")).unwrap();
        assert_eq!(r.status, "cancelled");
        assert_eq!(r.attempts, 0);
    }
    #[test]
    fn charset_recovery_is_lazy_and_bounded() {
        let cancel = AtomicBool::new(false);
        let mut seen = Vec::new();
        let report = recover_charset_password("aba", 1, 2, 20, &cancel, |p| {
            seen.push(p.to_owned());
            Ok(p == "ba")
        })
        .unwrap();
        assert_eq!(seen, ["a", "b", "aa", "ab", "ba"]);
        assert_eq!(report.password.as_deref(), Some("ba"));
        let report = recover_charset_password("abc", 1, 64, 2, &cancel, |_| Ok(false)).unwrap();
        assert_eq!(report.status, "limit_reached");
        assert_eq!(report.attempts, 2);
        assert!(recover_charset_password("", 1, 5, 2, &cancel, |_| Ok(false)).is_err());
    }
    #[cfg(windows)]
    #[test]
    #[ignore = "Windows IMAPI2FS and external 7-Zip interoperability smoke test"]
    fn iso_creation_roundtrip_with_chinese_name() {
        let temp = tempfile::tempdir().unwrap();
        let input = temp.path().join("中文.txt");
        fs::write(&input, b"ISO interoperability").unwrap();
        let output = temp.path().join("created.iso");
        create_iso(
            &[input.to_string_lossy().into_owned()],
            output.to_str().unwrap(),
        )
        .unwrap();
        let opts = crate::engine::EngineOptions::default();
        let entries = crate::engine::list(output.to_str().unwrap(), &opts).unwrap();
        assert!(entries.iter().any(|e| e.name == "中文.txt"));
        let dest = temp.path().join("out");
        crate::engine::extract(output.to_str().unwrap(), dest.to_str().unwrap(), &opts).unwrap();
        assert_eq!(
            fs::read(dest.join("中文.txt")).unwrap(),
            b"ISO interoperability"
        );
        assert!(create_iso(
            &[input.to_string_lossy().into_owned()],
            output.to_str().unwrap()
        )
        .is_err());
    }
    #[test]
    fn shell_plan_only_uses_owned_per_user_keys() {
        let commands = shell_menu_plan(std::env::current_exe().unwrap().to_str().unwrap()).unwrap();
        assert_eq!(commands.len(), 3);
        for command in commands {
            assert!(command[1].starts_with(r"HKCU\Software\Classes\*\shell\qing-zip"));
            assert!(!command.iter().any(|s| s.contains("UserChoice")));
        }
    }
    #[test]
    fn explorer_commands_use_shell_compatible_paths() {
        assert_eq!(explorer_executable_path(r"\\?\C:\中文 folder\qing-zip.exe").unwrap(), r"C:\中文 folder\qing-zip.exe");
        assert_eq!(explorer_executable_path(r"\\?\UNC\server\share\qing-zip.exe").unwrap(), r"\\server\share\qing-zip.exe");
        assert!(explorer_executable_path("bad\"path.exe").is_err());
        let commands=shell_menu_plan(std::env::current_exe().unwrap().to_str().unwrap()).unwrap();
        assert!(!commands[2][6].contains(r"\\?\"));
        assert!(commands[2][6].ends_with("\" \"%1\""));
        assert!(shell_menu_plan(std::env::temp_dir().to_str().unwrap()).is_err());
    }
}

//! Limited to two literal HKCU keys. No subprocess, recursive deletion,
//! registry transaction, default association or machine-wide access.
use super::{Field, Store, Values, CHANGED, COMMAND, EMPTY, FOREIGN, VERB};
use std::{
    io,
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, ERROR_SUCCESS},
    System::Registry::*,
    UI::Shell::{SHChangeNotify, SHCNE_ASSOCCHANGED, SHCNF_IDLIST},
};

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(Some(0)).collect()
}
fn checked(status: u32) -> Result<(), String> {
    if status == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(status as i32).to_string())
    }
}
struct Key(HKEY);
impl Drop for Key {
    fn drop(&mut self) {
        unsafe {
            RegCloseKey(self.0);
        }
    }
}
impl Key {
    fn open(path: &str, write: bool) -> Result<Option<Self>, String> {
        let mut raw = null_mut();
        let rights = KEY_QUERY_VALUE | if write { KEY_SET_VALUE } else { 0 };
        let status =
            unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, wide(path).as_ptr(), 0, rights, &mut raw) };
        if matches!(status, ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND) {
            return Ok(None);
        }
        checked(status)?;
        Ok(Some(Self(raw)))
    }

    fn create(path: &str) -> Result<Self, String> {
        let mut raw = null_mut();
        let mut disposition = 0;
        checked(unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                wide(path).as_ptr(),
                0,
                null(),
                REG_OPTION_NON_VOLATILE,
                KEY_QUERY_VALUE | KEY_SET_VALUE,
                null(),
                &mut raw,
                &mut disposition,
            )
        })?;
        let key = Self(raw);
        if disposition != REG_CREATED_NEW_KEY {
            return Err(CHANGED.into());
        }
        Ok(key)
    }

    fn counts(&self) -> Result<(u32, u32), String> {
        let (mut keys, mut values) = (0, 0);
        checked(unsafe {
            RegQueryInfoKeyW(
                self.0,
                null_mut(),
                null_mut(),
                null(),
                &mut keys,
                null_mut(),
                null_mut(),
                &mut values,
                null_mut(),
                null_mut(),
                null_mut(),
                null_mut(),
            )
        })?;
        Ok((keys, values))
    }

    fn value(&self, name: &str) -> Result<Option<Vec<u8>>, String> {
        let name = wide(name);
        let mut kind = 0;
        let mut len = 0;
        let status = unsafe {
            RegQueryValueExW(
                self.0,
                name.as_ptr(),
                null(),
                &mut kind,
                null_mut(),
                &mut len,
            )
        };
        if status == ERROR_FILE_NOT_FOUND {
            return Ok(None);
        }
        checked(status)?;
        if kind != REG_SZ || len > 65536 || len < 2 || len % 2 != 0 {
            return Err(FOREIGN.into());
        }
        let mut data = vec![0u8; len as usize];
        checked(unsafe {
            RegQueryValueExW(
                self.0,
                name.as_ptr(),
                null(),
                &mut kind,
                data.as_mut_ptr(),
                &mut len,
            )
        })?;
        if kind != REG_SZ || data.len() != len as usize {
            return Err(CHANGED.into());
        }
        Ok(Some(data))
    }
}

pub(super) struct User;
impl Store for User {
    fn read(&self) -> Result<Values, String> {
        let Some(root) = Key::open(VERB, false)? else {
            return Ok(EMPTY);
        };
        let command = Key::open(COMMAND, false)?;
        let title = root.value("")?;
        let icon = root.value("Icon")?;
        let path = command.as_ref().map(|k| k.value("")).transpose()?.flatten();
        let counts = root.counts()?;
        let command_counts = command.as_ref().map(Key::counts).transpose()?;
        let fields = [title, icon, path];
        super::validate_shape(&fields, counts, command_counts)?;
        Ok(fields)
    }

    fn replace(
        &mut self,
        field: Field,
        before: Option<&[u8]>,
        after: Option<&[u8]>,
    ) -> Result<(), String> {
        let (path, name) = field.location();
        let key = match Key::open(path, true)? {
            Some(key) => key,
            None if before.is_none() && after.is_some() => Key::create(path)?,
            None => return Err(CHANGED.into()),
        };
        if key.value(name)?.as_deref() != before {
            return Err(CHANGED.into());
        }
        let name = wide(name);
        match after {
            Some(value) => checked(unsafe {
                RegSetValueExW(
                    key.0,
                    name.as_ptr(),
                    0,
                    REG_SZ,
                    value.as_ptr(),
                    value.len() as u32,
                )
            }),
            None => checked(unsafe { RegDeleteValueW(key.0, name.as_ptr()) }),
        }
    }

    fn prune(&mut self) -> Result<(), String> {
        for path in [COMMAND, VERB] {
            if self.read()? != EMPTY {
                return Err(CHANGED.into());
            }
            let Some(key) = Key::open(path, false)? else {
                continue;
            };
            if key.counts()? != (0, 0) {
                return Err(CHANGED.into());
            }
            checked(unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, wide(path).as_ptr()) })?;
        }
        Ok(())
    }
}

pub(super) fn notify() {
    unsafe {
        SHChangeNotify(SHCNE_ASSOCCHANGED as i32, SHCNF_IDLIST, null(), null());
    }
}

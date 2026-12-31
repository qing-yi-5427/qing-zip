//! One guarded current-user Explorer verb used by CLI, settings and setup.
//! This module has no write access to file associations or historical verbs.
#[cfg(test)]
mod tests;
#[cfg(windows)]
mod windows;

#[cfg(windows)]
use std::path::Path;
pub(super) const VERB: &str = r"Software\Classes\*\shell\qing-zip";
const COMMAND: &str = r"Software\Classes\*\shell\qing-zip\command";
const FOREIGN: &str = "打开入口不完整或由其他程序管理，已保留现有设置。";
const CHANGED: &str = "打开入口已变化，请刷新后再试。";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Field {
    Title,
    Icon,
    Command,
}
impl Field {
    fn location(self) -> (&'static str, &'static str) {
        match self {
            Self::Title => (VERB, ""),
            Self::Icon => (VERB, "Icon"),
            Self::Command => (COMMAND, ""),
        }
    }
}

type Values = [Option<Vec<u8>>; 3];
const FIELDS: [Field; 3] = [Field::Title, Field::Icon, Field::Command];
const EMPTY: Values = [None, None, None];

fn executable(path: &str) -> Result<String, String> {
    let file = std::fs::canonicalize(path).map_err(|e| e.to_string())?;
    if !file.is_file()
        || !file
            .extension()
            .and_then(|s| s.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
    {
        return Err("请选择可执行程序文件。".into());
    }
    super::explorer_executable_path(file.to_str().ok_or("程序路径不是有效 Unicode。")?)
}

fn labels(exe: &str) -> [String; 3] {
    [
        "使用 qing-zip 打开".to_owned(),
        format!(r#""{exe}",0"#),
        format!(r#""{exe}" "%1""#),
    ]
}

fn owned(exe: &str) -> Values {
    labels(exe).map(|s| {
        Some(
            s.encode_utf16()
                .chain(Some(0))
                .flat_map(u16::to_le_bytes)
                .collect(),
        )
    })
}

/// Retain the review-only command representation for existing clients.
/// These strings are never executed by this module.
pub(super) fn plan(path: &str) -> Result<Vec<Vec<String>>, String> {
    let exe = executable(path)?;
    Ok(FIELDS
        .into_iter()
        .zip(labels(&exe))
        .map(|(field, value)| {
            let (key, name) = field.location();
            let mut args = vec!["add".into(), format!(r"HKCU\{key}")];
            if name.is_empty() {
                args.push("/ve".into());
            } else {
                args.extend(["/v".into(), name.into()]);
            }
            args.extend([
                "/t".into(),
                "REG_SZ".into(),
                "/d".into(),
                value,
                "/f".into(),
            ]);
            args
        })
        .collect())
}

/// read() also rejects unexpected value types, names and subkeys, including
/// delegated commands. No caller can request arbitrary registry keys.
trait Store {
    fn read(&self) -> Result<Values, String>;
    fn replace(
        &mut self,
        field: Field,
        before: Option<&[u8]>,
        after: Option<&[u8]>,
    ) -> Result<(), String>;
    fn prune(&mut self) -> Result<(), String>;
}

fn validate_shape(
    values: &Values,
    root: (u32, u32),
    command: Option<(u32, u32)>,
) -> Result<(), String> {
    let expected_root = (
        u32::from(command.is_some()),
        u32::from(values[0].is_some()) + u32::from(values[1].is_some()),
    );
    if root != expected_root || command.unwrap_or_default() != (0, u32::from(values[2].is_some())) {
        return Err(FOREIGN.into());
    }
    Ok(())
}

fn state(values: &Values, expected: &Values) -> Result<bool, String> {
    if *values == EMPTY {
        Ok(false)
    } else if values == expected {
        Ok(true)
    } else {
        Err(FOREIGN.into())
    }
}

/// Verify the complete prefix before each write. Restore only while the
/// observed prefix still matches this operation. A concurrent owner wins.
fn apply(store: &mut impl Store, expected: &Values, enable: bool) -> Result<bool, String> {
    let before = store.read()?;
    if state(&before, expected)? == enable {
        return Ok(false);
    }
    let target = if enable { expected } else { &EMPTY };
    let order = if enable { [0, 1, 2] } else { [2, 1, 0] };
    let mut written = 0;
    let mut current = before.clone();
    let result = (|| -> Result<(), String> {
        for index in order {
            if store.read()? != current {
                return Err(CHANGED.into());
            }
            store.replace(
                FIELDS[index],
                current[index].as_deref(),
                target[index].as_deref(),
            )?;
            current[index] = target[index].clone();
            written += 1;
        }
        if store.read()? != *target {
            return Err(CHANGED.into());
        }
        if !enable {
            store.prune()?;
        }
        if store.read()? != *target {
            return Err(CHANGED.into());
        }
        Ok(())
    })();
    if let Err(error) = result {
        for &index in order[..written].iter().rev() {
            if store.read().as_ref() != Ok(&current)
                || store
                    .replace(
                        FIELDS[index],
                        current[index].as_deref(),
                        before[index].as_deref(),
                    )
                    .is_err()
            {
                return Err(format!(
                    "{error} 注册状态再次变化，未覆盖新设置。请刷新后检查。"
                ));
            }
            current[index] = before[index].clone();
        }
        if written > 0 && enable && store.read().as_ref() == Ok(&EMPTY) {
            let _ = store.prune();
        }
        return Err(error);
    }
    Ok(true)
}

#[cfg(windows)]
fn prepare(path: &str) -> Result<(super::RegistrationLock, Values), String> {
    if std::env::var_os("QING_ZIP_ISOLATED").is_some() {
        return Err("隔离模式不可更改 Windows 集成。".into());
    }
    let exe = executable(path)?;
    if !Path::new(&exe).is_absolute() {
        return Err("打开入口需要绝对路径。".into());
    }
    Ok((super::registration_lock()?, owned(&exe)))
}

#[cfg(windows)]
pub(super) fn status(path: &str) -> Result<bool, String> {
    let (_guard, expected) = prepare(path)?;
    state(&windows::User.read()?, &expected)
}

#[cfg(windows)]
pub(super) fn set(path: &str, enabled: bool) -> Result<(), String> {
    let (_guard, expected) = prepare(path)?;
    if apply(&mut windows::User, &expected, enabled)? {
        windows::notify();
    }
    Ok(())
}

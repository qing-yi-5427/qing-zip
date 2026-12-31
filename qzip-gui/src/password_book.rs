use qzip_core::operations::Request;
use qzip_core::services::{Vault, VaultLabel};
use std::path::Path;

pub fn track_extraction(request: &mut Request) {
    if (request.operation == "extract"
        && (request.options.password.is_some() || request.password_id.is_some()))
        || matches!(request.operation.as_str(), "deep-extract" | "deep-resume")
    {
        request.options.extraction_password_use = Some(Default::default());
    }
}

fn vault() -> Result<Vault, String> {
    Vault::open(Vault::default_path()?).map_err(|_| "无法打开本机密码本".into())
}

/// A selected record is resolved by its ID only. Never search the vault.
pub(crate) fn require_explicit_selection(auto: Option<bool>) -> Result<(), String> {
    if auto == Some(true) {
        return Err("请手动输入密码，或从密码本选择一条记录。".into());
    }
    Ok(())
}

pub fn remember<'a>(passwords: impl IntoIterator<Item = (&'a str, &'a str)>) -> Result<(), String> {
    let mut entries = passwords.into_iter().peekable();
    if entries.peek().is_none() {
        return Ok(());
    }
    vault()?
        .remember_extraction_passwords(entries.map(|(path, password)| {
            let label = Path::new(path)
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("");
            (label, password)
        }))
        .map_err(|_| "无法保存解压密码".into())
}

pub fn password_book_list() -> Result<Vec<VaultLabel>, String> {
    vault()?
        .password_book_entries()
        .map_err(|_| "无法读取本机密码本".into())
}

pub fn password_book_get(id: String) -> Result<String, String> {
    vault()?
        .password_book_password(&id)
        .map_err(|_| "无法读取这条密码".into())
}

pub fn password_book_save(label: String, password: String) -> Result<VaultLabel, String> {
    if password.is_empty() {
        return Err("请输入密码".into());
    }
    qzip_core::engine_password::validate(&password)
        .map_err(|_| "密码中含有无法使用的控制字符。")?;
    if label.trim().len() > 1024 {
        return Err("备注过长，请缩短备注。".into());
    }
    if label.trim() == password {
        return Err("备注会显示在列表里，请勿填入密码。".into());
    }
    vault()?
        .save_password_book_entry(&label, &password)
        .map_err(|_| "无法保存这条密码".into())
}

pub fn password_book_delete(id: String) -> Result<(), String> {
    vault()?
        .remove_password_book_entry(&id)
        .map(|_| ())
        .map_err(|_| "无法删除这条密码".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_explicit_credentials_are_accepted() {
        assert!(require_explicit_selection(None).is_ok());
        assert!(require_explicit_selection(Some(false)).is_ok());
        assert!(require_explicit_selection(Some(true)).is_err());
    }
}

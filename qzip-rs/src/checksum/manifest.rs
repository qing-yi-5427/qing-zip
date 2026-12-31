use super::{hash_reader, CommonSelection, EngineOptions, HashInput};
use serde_json::{json, Value};
use std::{fs, io::Read, path::Path};

// The desktop returns one report over IPC. Bound the amount of input and
// the number of per-line results independently.
const MAX_BYTES: u64 = 16 * 1024 * 1024;
const MAX_ROWS: usize = 100_000;

fn fields(line: &str) -> Option<(&str, &str)> {
    let (digest, name) = if let Some(bsd) = line.strip_prefix("SHA256 (") {
        let (name, digest) = bsd.rsplit_once(") = ")?;
        (digest, name)
    } else {
        let (digest, tail) = line.split_at_checked(64)?;
        let tail = tail.strip_prefix([' ', '\t'])?;
        (digest, tail.strip_prefix([' ', '*']).unwrap_or(tail))
    };
    (digest.len() == 64 && digest.bytes().all(|c| c.is_ascii_hexdigit()) && !name.is_empty())
        .then_some((digest, name))
}

fn check_line(root: &Path, line: &str, control: &super::JobControl) -> Value {
    let Some((expected, name)) = fields(line) else {
        return json!({"status":"invalid","message":"此行应包含 SHA-256 和相对文件名"});
    };
    let relative = name.trim_start_matches("./");
    let relative = relative.strip_prefix(".\\").unwrap_or(relative);
    let Ok(relative) = crate::extract::relative_path(relative) else {
        return json!({"name":name,"status":"invalid","message":"需要根目录内的相对文件名"});
    };
    if name.ends_with(['/', '\\']) {
        return json!({"name":name,"status":"invalid","message":"清单条目应指向文件"});
    }
    let path = root.join(relative);
    let result = (|| {
        let mut input = HashInput::open(path.to_str().ok_or("无法读取该路径")?)?;
        let selection = CommonSelection { sha256: true, ..Default::default() };
        let (length, hashes) = hash_reader(&mut *input.source, input.before.len(), control, selection)?;
        input.verify()?;
        if length != input.before.len() { return Err("读取时文件大小发生变化".into()); }
        Ok::<_, String>(hashes["SHA256"].clone())
    })();
    match result {
        Ok(actual) if actual.eq_ignore_ascii_case(expected) => json!({"name":name,"status":"match"}),
        Ok(actual) => json!({"name":name,"status":"different","expected":expected,"actual":actual}),
        Err(_) if crate::engine::no_links(&path).is_ok() && path.try_exists().ok() == Some(false) =>
            json!({"name":name,"status":"missing"}),
        Err(error) => json!({"name":name,"status":"unreadable","message":error}),
    }
}

pub fn verify_manifest(manifest: &str, directory: &str, opts: &EngineOptions) -> Result<Value, String> {
    if directory.is_empty() { return Err("请选择核验根目录".into()); }
    let root = std::path::absolute(directory).map_err(|e| e.to_string())?;
    crate::engine::no_links(&root)?;
    if !fs::metadata(&root).map_err(|e| e.to_string())?.is_dir() {
        return Err("核验根目录须为文件夹".into());
    }
    #[cfg(windows)]
    let _directory = crate::engine_stream::pin_parent_names(&root.join("entry")).map_err(|e| e.to_string())?;
    let ctl = opts.control.clone().unwrap_or_default();
    ctl.check()?;
    let mut input = HashInput::open(manifest)?;
    if input.before.len() > MAX_BYTES { return Err("清单超过 16 MiB".into()); }
    let mut text = String::new();
    (&mut *input.source).take(MAX_BYTES + 1).read_to_string(&mut text)
        .map_err(|e| format!("请使用 UTF-8 校验清单：{e}"))?;
    input.verify()?;
    if text.len() as u64 > MAX_BYTES { return Err("清单超过 16 MiB".into()); }
    let text = text.trim_start_matches('\u{feff}');
    let child = super::JobControl { cancelled: ctl.cancelled.clone(), ..Default::default() };
    let count = text.lines().filter(|s| !s.trim().is_empty() && !s.starts_with('#')).count();
    if count == 0 { return Err("清单没有要核验的条目".into()); }
    if count > MAX_ROWS { return Err("清单超过 100,000 条记录".into()); }
    let mut rows = Vec::with_capacity(count);
    for (index, line) in text.lines().enumerate() {
        ctl.check()?;
        if line.trim().is_empty() || line.starts_with('#') { continue; }
        ctl.set("checksum", Some((100 * rows.len() / count) as u8), "正在核验 SHA-256 清单");
        let mut row = check_line(&root, line, &child);
        row["line"] = json!(index + 1);
        rows.push(row);
    }
    ctl.check()?;
    ctl.set("complete", Some(100), "清单核验完成");
    let valid = rows.iter().all(|row| row["status"] == "match");
    Ok(json!({"valid":valid,"manifest_entries":rows}))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn manifest_verifies_relative_names_and_reports_each_outcome() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("目录");
        fs::create_dir(&root).unwrap();
        fs::write(root.join("空 file.txt"), []).unwrap();
        let empty = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
        let manifest = dir.path().join("checks.sha256");
        fs::write(&manifest, format!("\u{feff}# list\r\n{empty} *空 file.txt\r\nSHA256 (./空 file.txt) = {empty}\n{}  空 file.txt\n{empty}  absent\n{empty}  ../outside\nbad line\n", "1".repeat(64))).unwrap();
        let result = verify_manifest(manifest.to_str().unwrap(), root.to_str().unwrap(), &Default::default()).unwrap();
        let rows = result["manifest_entries"].as_array().unwrap();
        assert_eq!(rows.iter().map(|r| r["status"].as_str().unwrap()).collect::<Vec<_>>(),
            ["match", "match", "different", "missing", "invalid", "invalid"]);
        assert_eq!(rows[0]["line"], 2);
    }
}

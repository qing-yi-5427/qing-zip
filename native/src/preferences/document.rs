//! Read and publish exactly one bounded settings document. All public writes
//! run on a worker holding the stable settings lock, never in GPUI rendering.
//! Other programs may ignore that lock. Recheck their bytes on every attempt.
use super::{Disk, Preferences};
use std::{
    fs,
    io::{Read, Write},
    path::Path,
    time::Duration,
};
use tempfile::NamedTempFile;

const LIMIT: u64 = 4 * 1024 * 1024;
const BACKOFF_MS: [u64; 4] = [8, 16, 32, 64];

#[derive(Debug)]
pub(super) struct UnsupportedSchema(u32);

impl std::fmt::Display for UnsupportedSchema {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "当前版本无法读取第 {} 版配置。请用对应版本打开。",
            self.0
        )
    }
}

impl std::error::Error for UnsupportedSchema {}

pub(super) struct Snapshot {
    pub value: Preferences,
    original: Option<Vec<u8>>,
}

fn bytes(path: &Path) -> anyhow::Result<Option<Vec<u8>>> {
    let file = match fs::File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    let len = file.metadata()?.len();
    anyhow::ensure!(len <= LIMIT, "配置过大");
    let mut data = Vec::with_capacity(len as usize + 1);
    file.take(LIMIT + 1).read_to_end(&mut data)?;
    anyhow::ensure!(data.len() as u64 <= LIMIT, "配置过大");
    Ok(Some(data))
}

impl Snapshot {
    pub(super) fn fresh(value: Preferences) -> Self {
        Self {
            value,
            original: None,
        }
    }

    pub(super) fn load(path: &Path) -> anyhow::Result<Option<Self>> {
        let Some(original) = bytes(path)? else {
            return Ok(None);
        };
        let disk: Disk = match serde_json::from_slice(&original) {
            Ok(disk) => disk,
            Err(error) => {
                // Future preferences can change shape. Check the version
                // independently only when ordinary deserialization fails.
                #[derive(serde::Deserialize)]
                struct Header {
                    schema: u32,
                }
                if let Ok(header) = serde_json::from_slice::<Header>(&original)
                    && header.schema != 1
                {
                    return Err(UnsupportedSchema(header.schema).into());
                }
                return Err(error.into());
            }
        };
        anyhow::ensure!(disk.schema == 1, UnsupportedSchema(disk.schema));
        Ok(Some(Self {
            value: disk.preferences,
            original: Some(original),
        }))
    }

    pub(super) fn save(self, path: &Path) -> anyhow::Result<()> {
        self.publish(path, std::thread::sleep)
    }

    fn publish(mut self, path: &Path, mut pause: impl FnMut(Duration)) -> anyhow::Result<()> {
        self.value.normalize();
        let data = serde_json::to_vec_pretty(&Disk {
            schema: 1,
            preferences: self.value,
        })?;
        anyhow::ensure!(data.len() as u64 <= LIMIT, "配置过大");
        let dir = path
            .parent()
            .ok_or_else(|| anyhow::anyhow!("没有上级目录"))?;
        fs::create_dir_all(dir)?;
        let mut file = NamedTempFile::new_in(dir)?;
        file.write_all(&data)?;
        file.as_file().sync_all()?;

        let mut backoff = BACKOFF_MS.into_iter();
        loop {
            let result = if let Some(expected) = &self.original {
                anyhow::ensure!(
                    bytes(path)?.as_ref() == Some(expected),
                    "设置文件已更改或移走。为保留最新内容，请重新打开后再试。"
                );
                file.persist(path)
            } else {
                file.persist_noclobber(path)
            };
            let Err(e) = result else { return Ok(()) };
            // Windows can deny a rename briefly while a reader holds the
            // old file. Never change ACLs, unlink the old file, or retry
            // indefinitely. Report a lasting refusal to the caller.
            let Some(delay) = backoff
                .next()
                .filter(|_| matches!(e.error.raw_os_error(), Some(5 | 32 | 33)))
            else {
                return Err(e.error.into());
            };
            file = e.file;
            pause(Duration::from_millis(delay));
        }
    }
}

#[cfg(test)]
mod tests;

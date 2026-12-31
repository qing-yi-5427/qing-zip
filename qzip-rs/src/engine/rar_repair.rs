//! User-initiated recovery. Only the independently verified, complete set is
//! published, under a new name, with source and destination pinned throughout.
use super::{
    absolute, control, rename_handle_noclobber_in, validate_name, validate_transaction_root,
    CheckedDirectories, EngineOptions, JobControl,
};
use crate::{
    engine_stream::{pin, PinnedSource},
    motw::{self, ZoneIdentifier},
    private_stage::{self, PrivateStage},
    rar_family::{rev_header, Family, MAX_VOLUMES},
};
use rars::rar50::Rev5VolumeMeta;
use std::{
    collections::BTreeSet,
    fs::File,
    io::{Read, Seek, SeekFrom, Write},
    os::windows::fs::OpenOptionsExt,
    path::Path,
};

const MIB: u64 = 1024 * 1024;
// RAR5 REV processing is striped. RAR3 and inline records use the library's
// whole-buffer APIs and are admitted by size *before* reading.
const BUFFERED_LIMIT: u64 = 256 * MIB;
const MAX_MISSING: usize = 64;
type Result<T> = std::result::Result<T, String>;
fn io(e: std::io::Error) -> String {
    e.to_string()
}

fn leaf(name: &str) -> Result<&str> {
    if validate_name(name)?.as_os_str() != name || Path::new(name).components().count() != 1 {
        return Err("无效的恢复文件名".into());
    }
    Ok(name)
}

struct Input {
    file: PinnedSource,
    len: u64,
}
impl Input {
    fn open(path: &Path, zone: &mut ZoneIdentifier) -> Result<Self> {
        let file = pin(path)?;
        let len = file.metadata().map_err(io)?.len();
        let origin = motw::archive_context(path)?;
        if origin.more_restrictive_than(zone) {
            *zone = origin;
        }
        Ok(Self { file, len })
    }

    fn crc(&mut self, offset: u64, length: u64, ctl: &JobControl) -> Result<u32> {
        self.file.seek(SeekFrom::Start(offset)).map_err(io)?;
        let mut hasher = crc32fast::Hasher::new();
        let mut buf = vec![0; MIB as usize];
        let mut left = length;
        while left > 0 {
            ctl.check()?;
            let chunk = &mut buf[..left.min(MIB) as usize];
            self.file.read_exact(chunk).map_err(io)?;
            hasher.update(chunk);
            left -= chunk.len() as u64;
        }
        self.file.seek(SeekFrom::Start(offset)).map_err(io)?;
        Ok(hasher.finalize())
    }

    fn buffered(&mut self, ctl: &JobControl) -> Result<Vec<u8>> {
        if self.len > BUFFERED_LIMIT {
            return Err("内置恢复记录或旧式 REV 超出 256 MiB 处理上限".into());
        }
        self.file.rewind().map_err(io)?;
        let mut buf = vec![0; self.len as usize];
        for chunk in buf.chunks_mut(MIB as usize) {
            ctl.check()?;
            self.file.read_exact(chunk).map_err(io)?;
        }
        Ok(buf)
    }
}

struct RecoveryVolume {
    input: Input,
    row: usize,
    trailer: bool,
}
#[derive(PartialEq, Eq)]
struct Layout {
    count: usize,
    parity: usize,
    bytes: u64,
    rev5: Option<Rev5VolumeMeta>,
}

fn parity(
    family: &Family,
    zone: &mut ZoneIdentifier,
    ctl: &JobControl,
) -> Result<(Layout, Vec<RecoveryVolume>)> {
    let mut layout = None;
    let mut rows = BTreeSet::new();
    let mut volumes = Vec::new();
    for name in &family.recovery {
        ctl.check()?;
        let mut input = Input::open(&family.parent.join(leaf(name)?), zone)?;
        let mut trailer = false;
        let (info, row) = if let Some((mut meta, start)) = rev_header(&mut input.file)? {
            let bytes = input.len.checked_sub(start).ok_or("REV 恢复卷被截断")?;
            let count = usize::from(meta.data_count);
            let parity = usize::from(meta.recovery_count);
            let row = usize::from(meta.recovery_number) - count;
            if count == 0
                || count > MAX_VOLUMES
                || parity > MAX_VOLUMES
                || bytes == 0
                || bytes % 2 != 0
                || meta
                    .data_volumes
                    .iter()
                    .any(|v| v.file_size == 0 || v.file_size > bytes)
                || input.crc(start, bytes, ctl)? != meta.payload_crc32
            {
                return Err(format!("REV 恢复卷无效或校验失败：{name}"));
            }
            // Compare the complete data table across rows, excluding row-local fields.
            meta.recovery_number = 0;
            meta.payload_crc32 = 0;
            (
                Layout {
                    count,
                    parity,
                    bytes,
                    rev5: Some(meta),
                },
                row,
            )
        } else {
            let (count, parity, row) = if let Some(info) = family.old_rev_info(name) {
                info
            } else {
                let mut tail = [0u8; 7];
                input.file.seek(SeekFrom::End(-7)).map_err(io)?;
                input.file.read_exact(&mut tail).map_err(io)?;
                let (data, parity, row) =
                    (tail[0] as usize + 1, tail[1] as usize + 1, tail[2] as usize);
                if row >= parity
                    || data + parity > 255
                    || input.crc(0, input.len - 4, ctl)?
                        != u32::from_le_bytes(tail[3..].try_into().unwrap())
                {
                    return Err(format!("旧式 REV 恢复卷校验失败：{name}"));
                }
                trailer = true;
                (data, parity, row)
            };
            if input.len.saturating_mul((count + parity) as u64) > BUFFERED_LIMIT {
                return Err("旧式 REV 整组超过 256 MiB 处理上限".into());
            }
            (
                Layout {
                    count,
                    parity,
                    bytes: input.len,
                    rev5: None,
                },
                row,
            )
        };
        if !rows.insert(row) || layout.as_ref().is_some_and(|other| other != &info) {
            return Err("恢复卷重复或不属于同一组，请核对 REV 文件".into());
        }
        layout = Some(info);
        volumes.push(RecoveryVolume {
            input,
            row,
            trailer,
        });
    }
    Ok((layout.ok_or("未找到同名 REV 恢复卷")?, volumes))
}

struct Work<'a> {
    ctl: &'a JobControl,
    stage: &'a PrivateStage,
    zone: ZoneIdentifier,
}

impl Work<'_> {
    fn write_output(&self, name: &str, data: &[u8]) -> Result<()> {
        let mut file = private_stage::create_child_file(self.stage.root(), leaf(name)?.as_ref())?;
        for part in data.chunks(MIB as usize) {
            self.ctl.check()?;
            file.write_all(part).map_err(io)?;
        }
        motw::apply_to_file(&file, Some(&self.zone))?;
        file.sync_all().map_err(io)
    }

    fn inline(&mut self, input: &mut Input, name: &str, opts: &EngineOptions) -> Result<()> {
        let bytes = input.buffered(self.ctl)?;
        if !bytes.starts_with(b"Rar!\x1a\x07") {
            return Err("请选择 RAR 压缩包或同组 REV 文件".into());
        }
        let token = rars::ReadCancellation::new();
        let options = rars::ArchiveReadOptions::with_optional_password(
            opts.password.as_deref().map(str::as_bytes),
        )
        .with_max_header_count(512_000)
        .with_max_header_bytes(64 * MIB)
        .with_cancellation(&token);
        // The library has its own cancellation token. Disconnecting this
        // channel wakes the bridge immediately, including on parse failure.
        let result = std::thread::scope(|scope| {
            let (done, wait) = std::sync::mpsc::channel::<()>();
            let signal = token.clone();
            let ctl = self.ctl;
            scope.spawn(move || {
                while matches!(
                    wait.recv_timeout(std::time::Duration::from_millis(50)),
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout)
                ) {
                    if ctl.check().is_err() {
                        signal.cancel();
                        break;
                    }
                }
            });
            let result = if bytes.starts_with(b"Rar!\x1a\x07\x01\x00") {
                // A broken file header can prevent normal archive parsing.
                rars::rar50::repair_inline_recovery_bytes_with_options(&bytes, options)
            } else {
                rars::ArchiveReader::read_owned_with_options(bytes, options)
                    .and_then(|archive| archive.repair_recovery_with_options(options))
            };
            drop(done);
            result
        });
        self.ctl.check()?;
        let repaired =
            result.map_err(|e| format!("无法使用内置恢复记录，请检查是否有同组 REV 文件：{e}"))?;
        if !repaired.report.changed {
            return Err("未发现需要恢复的 RAR 数据，请使用完整性检查".into());
        }
        self.write_output(name, &repaired.data)
    }

    fn volumes(&mut self, family: &Family) -> Result<Vec<String>> {
        let (layout, mut recovery) = parity(family, &mut self.zone, self.ctl)?;
        if family.files.keys().any(|&i| i > layout.count) {
            return Err("RAR 分卷编号与恢复卷不符".into());
        }
        let mut data = Vec::with_capacity(layout.count);
        let mut damaged = Vec::new();
        let mut missing = Vec::new();
        for i in 1..=layout.count {
            self.ctl.check()?;
            let mut source = None;
            if let Some(name) = family.files.get(&i) {
                let mut input = Input::open(&family.parent.join(leaf(name)?), &mut self.zone)?;
                let valid = if let Some(meta) = &layout.rev5 {
                    let expected = &meta.data_volumes[i - 1];
                    input.len == expected.file_size
                        && input.crc(0, input.len, self.ctl)? == expected.crc32
                } else {
                    if input.len > layout.bytes {
                        return Err("旧式 RAR 分卷大小与恢复卷不符".into());
                    }
                    true
                };
                if valid {
                    source = Some(input);
                } else {
                    damaged.push(input);
                }
            }
            if source.is_none() {
                missing.push(family.name(i));
            }
            data.push(source);
        }
        if !damaged.is_empty() && data.iter().all(Option::is_none) {
            return Err("现有 RAR 分卷与 REV 记录均不匹配，请确认来源".into());
        }
        if missing.is_empty() {
            return Err("各卷均在，未发现 REV 可恢复的缺卷或损坏".into());
        }
        if missing.len() > recovery.len() {
            return Err(format!(
                "恢复卷不足，还需 {} 个有效的 REV 文件",
                missing.len() - recovery.len()
            ));
        }
        if missing.len() > MAX_MISSING {
            return Err("需要重建的分卷超过 64 个".into());
        }
        self.ctl.set("recovering", Some(0), "重建分卷");
        if let Some(meta) = &layout.rev5 {
            self.rev5(
                family,
                meta,
                layout.bytes,
                &mut data,
                &mut recovery[..missing.len()],
            )?;
        } else {
            self.rev3(family, layout.parity, &mut data, &mut recovery)?;
        }
        Ok(missing)
    }

    fn rev5(
        &self,
        family: &Family,
        meta: &Rev5VolumeMeta,
        len: u64,
        data: &mut [Option<Input>],
        revs: &mut [RecoveryVolume],
    ) -> Result<()> {
        let mut outputs = (1..=data.len())
            .map(|i| {
                private_stage::create_child_file(self.stage.root(), leaf(&family.name(i))?.as_ref())
            })
            .collect::<Result<Vec<_>>>()?;
        let mut sums = vec![crc32fast::Hasher::new(); outputs.len()];
        // Keep the sum of input buffers below 16 MiB. All stripes start on a
        // GF(2^16) word boundary. Final short data volumes use zero padding.
        let stripe = (16 * MIB / (data.len() + revs.len()) as u64).min(MIB) & !1;
        let mut offset = 0;
        while offset < len {
            self.ctl.check()?;
            let n = stripe.min(len - offset) as usize;
            let mut chunks = Vec::with_capacity(data.len());
            for input in data.iter_mut() {
                chunks.push(if let Some(input) = input {
                    let mut bytes =
                        vec![0; input.len.saturating_sub(offset).min(n as u64) as usize];
                    input.file.read_exact(&mut bytes).map_err(io)?;
                    Some(bytes)
                } else {
                    None
                });
            }
            let mut rows = Vec::with_capacity(revs.len());
            for rev in revs.iter_mut() {
                let mut bytes = vec![0; n];
                rev.input.file.read_exact(&mut bytes).map_err(io)?;
                rows.push((rev.row, bytes));
            }
            let inputs = chunks.iter().map(Option::as_deref).collect::<Vec<_>>();
            let parity = rows
                .iter()
                .map(|(row, buf)| (*row, buf.as_slice()))
                .collect::<Vec<_>>();
            let decoded = rars::recovery::rar5::reconstruct_data_shards(&inputs, &parity)
                .map_err(|e| format!("无法重建 RAR 分卷：{e}"))?;
            for (i, bytes) in decoded.iter().enumerate() {
                self.ctl.check()?;
                let take = meta.data_volumes[i]
                    .file_size
                    .saturating_sub(offset)
                    .min(n as u64) as usize;
                sums[i].update(&bytes[..take]);
                outputs[i].write_all(&bytes[..take]).map_err(io)?;
            }
            offset += n as u64;
            self.ctl.set(
                "recovering",
                Some((offset.saturating_mul(100) / len) as u8),
                "重建分卷",
            );
        }
        for (i, sum) in sums.into_iter().enumerate() {
            if sum.finalize() != meta.data_volumes[i].crc32 {
                return Err(format!("恢复后校验失败：{}", family.name(i + 1)));
            }
            motw::apply_to_file(&outputs[i], Some(&self.zone))?;
            outputs[i].sync_all().map_err(io)?;
        }
        Ok(())
    }

    fn rev3(
        &self,
        family: &Family,
        parity: usize,
        data: &mut [Option<Input>],
        revs: &mut [RecoveryVolume],
    ) -> Result<()> {
        let data = data
            .iter_mut()
            .map(|src| src.as_mut().map(|v| v.buffered(self.ctl)).transpose())
            .collect::<Result<Vec<_>>>()?;
        let mut rows = Vec::new();
        for rev in revs {
            let mut bytes = rev.input.buffered(self.ctl)?;
            if rev.trailer {
                let end = bytes.len();
                bytes[end - 7..].fill(0);
            }
            rows.push((rev.row, bytes));
        }
        let inputs = data.iter().map(Option::as_deref).collect::<Vec<_>>();
        let revs = rows
            .iter()
            .map(|(i, row)| (*i, row.as_slice()))
            .collect::<Vec<_>>();
        let mut write_error = None;
        rars::rar15_40::repair_rev3_volumes_to(&inputs, parity, &revs, |index, bytes| {
            if write_error.is_none() {
                if data[index].as_ref().is_some_and(|old| old != bytes) {
                    write_error = Some("旧式 REV 结果与现有分卷不一致".into());
                } else {
                    write_error = self.write_output(&family.name(index + 1), bytes).err();
                }
            }
            Ok(())
        })
        .map_err(|e| format!("无法重建旧式 RAR 分卷：{e}"))?;
        write_error.map_or(Ok(()), Err)
    }
}

pub(crate) fn repair(path: &str, dest: &str, opts: &EngineOptions) -> Result<serde_json::Value> {
    let _policy = crate::machine_policy::native("RAR recovery")?;
    let ctl = control(opts);
    ctl.check()?;
    let path = absolute(path)?;
    let name = leaf(
        path.file_name()
            .and_then(|s| s.to_str())
            .ok_or("请选择 RAR 或 REV 文件")?,
    )?;
    let dest = absolute(dest)?;
    leaf(
        dest.file_name()
            .and_then(|s| s.to_str())
            .ok_or("请指定新的恢复目录")?,
    )?;
    let parent = dest.parent().ok_or("请指定恢复目录的上级文件夹")?;
    let mut guards = CheckedDirectories::default();
    guards.check(parent)?;
    if dest.try_exists().map_err(io)? {
        return Err("恢复目录已存在，请使用新目录".into());
    }
    let parent_pin = File::options()
        .access_mode(0x20081)
        .share_mode(3)
        .custom_flags(0x02200000)
        .open(parent)
        .map_err(io)?;
    validate_transaction_root(&parent_pin, parent)?;
    let mut zone = ZoneIdentifier::unmarked();
    let mut source = Input::open(&path, &mut zone)?;
    let family = Family::discover(&path).ok_or("请选择 RAR 文件或同名的 .partN.rev 恢复卷")?;
    let stage = private_stage::create(parent, &parent_pin)?;
    let mut work = Work {
        ctl: &ctl,
        stage: &stage,
        zone,
    };
    ctl.set("recovering", None, "检查恢复记录");
    let (first, restored, method) = if family.recovery.is_empty() {
        if family.files.len() != 1 || !family.files.contains_key(&1) {
            return Err("请将配套 REV 恢复卷放到分卷所在目录".into());
        }
        work.inline(&mut source, name, opts)?;
        (name.to_owned(), vec![name.to_owned()], "RR")
    } else {
        (family.name(1), work.volumes(&family)?, "REV")
    };
    ctl.check()?;
    ctl.set("testing", None, "校验恢复后的完整压缩包");
    let candidate = stage.path().join(&first);
    let test_opts = EngineOptions {
        password: opts.password.clone(),
        control: Some(ctl.clone()),
        ..Default::default()
    };
    crate::operations::test_archive(candidate.to_str().ok_or("无效的临时目录")?, &test_opts)
        .map_err(|e| format!("恢复副本未通过完整性检查：{e}"))?;
    ctl.begin_repair_publication()?;
    if !rename_handle_noclobber_in(stage.root(), &dest, Some(&parent_pin))? {
        return Err("无法保存恢复副本，请检查新目录名称和权限".into());
    }
    stage.keep();
    Ok(
        serde_json::json!({"directory": dest, "archive": dest.join(first), "restored": restored,
        "method": method, "verified": true}),
    )
}

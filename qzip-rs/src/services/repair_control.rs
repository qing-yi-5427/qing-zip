//! Cooperative checkpoints for a ZIP repair. A rejected local record is
//! recoverable. Cancelling the job discards the entire unpublished candidate.
use super::{repair_crc, safe_ancestors};
use crate::engine::JobControl;
use std::io::{Read, Write};
use std::path::Path;

#[cfg(test)]
mod tests;

const IO_BLOCK: usize = 1024 * 1024;

pub(super) struct Work<'a> {
    pub(super) control: &'a JobControl,
    pub(super) remaining: u64,
}

impl Work<'_> {
    pub(super) fn charge(&mut self, count: u64) -> Result<(), String> {
        if count > self.remaining {
            self.remaining = 0;
            return Err("repair verification work limit exceeded".into());
        }
        self.remaining -= count;
        Ok(())
    }

    pub(super) fn stored_crc(&self, payload: &[u8]) -> Result<u32, String> {
        let mut crc = u32::MAX;
        for block in payload.chunks(IO_BLOCK) {
            self.control.check()?;
            crc = repair_crc(crc, block);
        }
        Ok(!crc)
    }
}

#[inline]
pub(super) fn check_scan(control: &JobControl, at: usize) -> Result<(), String> {
    if at & 0xffff == 0 {
        control.check()?;
    }
    Ok(())
}

pub(super) fn read(
    control: &JobControl,
    mut bounded: impl Read,
    bytes: &mut Vec<u8>,
) -> Result<(), String> {
    loop {
        control.check()?;
        let count = bounded
            .by_ref()
            .take(IO_BLOCK as u64)
            .read_to_end(bytes)
            .map_err(|e| e.to_string())?;
        if count == 0 {
            return Ok(());
        }
    }
}

pub(super) fn write(
    control: &JobControl,
    writer: &mut impl Write,
    bytes: &[u8],
) -> Result<(), String> {
    for block in bytes.chunks(IO_BLOCK) {
        control.check()?;
        writer.write_all(block).map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub(super) fn checked_record<T>(
    control: &JobControl,
    offset: usize,
    record: Result<T, String>,
    skipped: &mut Vec<String>,
) -> Result<Option<T>, String> {
    // A cancellation from a decoder must not be turned into a skipped
    // record, including when another valid entry was already recovered.
    control.check()?;
    match record {
        Ok(entry) => Ok(Some(entry)),
        Err(reason) => {
            if skipped.len() < 1000 {
                skipped.push(format!("offset {offset}: {reason}"));
            }
            Ok(None)
        }
    }
}

pub(super) fn publish(
    control: &JobControl,
    temp: tempfile::NamedTempFile,
    output: &str,
) -> Result<(), String> {
    control.check()?;
    temp.as_file().sync_all().map_err(|e| e.to_string())?;
    safe_ancestors(Path::new(output))?;
    control.begin_repair_publication()?;
    temp.persist_noclobber(output)
        .map_err(|e| e.error.to_string())?;
    Ok(())
}

//! Readers that look for adjacent volumes must only see the files in the
//! publication receipt. Never enumerate the user's folder for that purpose.
use super::*;
use crate::engine::created_output::{matches_digest, UNCONFIRMED};

fn standalone(input: &Path, file: &mut File) -> Result<bool, String> {
    let ext = input.extension().and_then(|s| s.to_str()).unwrap_or("");
    match ext.to_ascii_lowercase().as_str() {
        "zip" | "zipx" => single_disk(file),
        "7z" => Ok(zip_input_probe::signature(file)? == Some("7z")),
        // The publisher has already authenticated this object and its bytes.
        // None of these single-file writers has a volume discovery protocol.
        "tar" | "gz" | "bz2" | "xz" | "zst" | "br" | "lz4" | "lz5" | "liz" | "lzh" | "iso" => {
            Ok(true)
        }
        _ => Ok(false),
    }
}

pub(in crate::engine) fn with_created<T>(
    input: &Path,
    anchor: &mut File,
    parts: &mut Vec<(PathBuf, File)>,
    digests: &[[u8; 32]],
    opts: &EngineOptions,
    verify: impl FnOnce(&str) -> Result<T, String>,
) -> Result<T, String> {
    let ctl = control(opts);
    ctl.check()?;
    if parts.is_empty() {
        if standalone(input, anchor)? {
            return verify(input.to_str().ok_or(UNCONFIRMED)?);
        }
        parts.push((
            input.to_owned(),
            anchor.try_clone().map_err(|_| UNCONFIRMED)?,
        ));
    }
    if parts.first().is_none_or(|(path, _)| path != input) {
        return Err(UNCONFIRMED.into());
    }

    // Do not change the link count, change time or attributes of a new
    // output while certifying its revision. Use a private byte copy for
    // split or ambiguous inputs, with every original still pinned.
    let stage = copy_family(parts, &ctl)?;
    let fixed = stage.path().join(input.file_name().ok_or(UNCONFIRMED)?);
    let mut pinned = Vec::with_capacity(parts.len());
    for ((path, _), expected) in parts.iter().zip(digests) {
        ctl.check()?;
        let copy = stage.path().join(path.file_name().ok_or(UNCONFIRMED)?);
        let file = crate::engine_stream::open_source_leaf(&copy).map_err(|_| UNCONFIRMED)?;
        if !matches_digest(&file, expected, &ctl)? {
            return Err(UNCONFIRMED.into());
        }
        pinned.push(file);
    }
    let ext = input.extension().and_then(|s| s.to_str()).unwrap_or("");
    let page = if opts.codepage.is_none() && numeric_zip(input, ext) {
        crate::zip_names::detect_parts(parts, &ctl).codepage(opts)
    } else {
        None
    };
    ctl.check()?;
    VIEWS.with(|views| {
        views
            .borrow_mut()
            .push((input.to_owned(), fixed.clone(), page))
    });
    let _view = ViewScope;
    ACTIVE.with(|paths| paths.borrow_mut().push(fixed.clone()));
    let _scope = Scope;
    verify(fixed.to_str().ok_or(UNCONFIRMED)?)
}

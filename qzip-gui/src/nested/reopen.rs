//! A member path alone does not identify an open inner archive. Keep the
//! reviewed parent pinned across both registry lookups and any extraction.
use super::{key, EngineOptions, NestedArchive, Session};
use qzip_core::engine::ReviewedInput;
use std::path::Path;

const CHANGED: &str = "外层压缩包、名称编码或成员已变化。原来的内层标签仍保留，请先另存需要的内容，再关闭旧标签并重新打开。";

pub(super) fn review(
    parent: &str,
    expected: Option<&str>,
    options: &EngineOptions,
) -> Result<ReviewedInput, String> {
    let path = Path::new(parent);
    let control = options.control.clone().unwrap_or_default();
    match ReviewedInput::checked(path, expected, &control)? {
        Some(review) => Ok(review),
        None => ReviewedInput::capture(path, &control),
    }
}

/// False requests a fresh read outside the registry lock, once after an
/// acknowledged local edit. The existing work file and any unsaved edits
/// keep their own ownership throughout this check.
pub(super) fn matches(
    session: &mut Session,
    member: &str,
    options: &EngineOptions,
    revision: &str,
    fresh: Option<&NestedArchive>,
) -> Result<bool, String> {
    if session.conflict
        || key(&session.member) != key(member)
        || session.options.codepage != options.codepage
    {
        return Err(CHANGED.into());
    }
    if let Some(bound) = &session.parent_review {
        return if bound == revision {
            Ok(true)
        } else {
            Err(CHANGED.into())
        };
    }
    let Some(fresh) = fresh else {
        return Ok(false);
    };
    if !session.archive.same_opened_member(fresh)? {
        return Err(CHANGED.into());
    }
    session.parent_review = Some(revision.to_owned());
    Ok(true)
}

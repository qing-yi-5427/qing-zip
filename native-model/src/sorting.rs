use crate::{columns::timestamp, listing::Rows, Column};
use std::cmp::Ordering;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Globalization::{
    LCMapStringEx, LCMAP_SORTKEY, NORM_IGNORECASE, SORT_DIGITSASNUMBERS,
};

/// Case folding and arbitrary-length decimal runs for ASCII-only listings.
/// Long runs must not overflow an integer or force a heap allocation.
fn filename(a: &str, b: &str, numeric: bool) -> Ordering {
    if !numeric {
        return a
            .bytes()
            .map(|b| b.to_ascii_lowercase())
            .cmp(b.bytes().map(|b| b.to_ascii_lowercase()));
    }
    let (mut a, mut b) = (a.as_bytes(), b.as_bytes());
    while let (Some(&left), Some(&right)) = (a.first(), b.first()) {
        if left.is_ascii_digit() && right.is_ascii_digit() {
            let part = |s: &[u8]| {
                s.iter()
                    .position(|c| !c.is_ascii_digit())
                    .unwrap_or(s.len())
            };
            let (na, nb) = (part(a), part(b));
            let skip = |s: &[u8]| s.iter().position(|&c| c != b'0').unwrap_or(s.len());
            let (x, y) = (&a[skip(&a[..na])..na], &b[skip(&b[..nb])..nb]);
            let order = x.len().cmp(&y.len()).then_with(|| x.cmp(y));
            if order != Ordering::Equal {
                return order;
            }
            a = &a[na..];
            b = &b[nb..];
        } else {
            let order = left.to_ascii_lowercase().cmp(&right.to_ascii_lowercase());
            if order != Ordering::Equal {
                return order;
            }
            a = &a[1..];
            b = &b[1..];
        }
    }
    a.len().cmp(&b.len())
}

/// Produce Windows locale keys once per visible name instead of converting
/// UTF-8 at every comparison. Never mix two collations in one ordering.
struct Keys {
    bytes: Vec<u8>,
    offsets: Vec<usize>,
}

impl Keys {
    fn build<'a>(ids: &[usize], numeric: bool, leaf: &impl Fn(usize) -> &'a str) -> Option<Self> {
        let mut result = Self {
            bytes: Vec::with_capacity(ids.len() * 20),
            offsets: Vec::with_capacity(ids.len() + 1),
        };
        let flags =
            LCMAP_SORTKEY | NORM_IGNORECASE | if numeric { SORT_DIGITSASNUMBERS } else { 0 };
        let mut wide = Vec::new();
        let mut scratch = vec![0_u16; 128];
        for &id in ids {
            result.offsets.push(result.bytes.len());
            let name = leaf(id);
            if name.is_empty() {
                continue;
            }
            wide.clear();
            wide.extend(name.encode_utf16());
            let count = i32::try_from(wide.len()).ok()?;
            let map = |out: *mut u16, capacity: i32| {
                // SAFETY: wide has count initialized UTF-16 units, out either
                // points at a suitably aligned writable buffer of capacity
                // bytes (LCMAP_SORTKEY) or requests the necessary byte count.
                unsafe {
                    LCMapStringEx(
                        null(),
                        flags,
                        wide.as_ptr(),
                        count,
                        out,
                        capacity,
                        null(),
                        null(),
                        0,
                    )
                }
            };
            let mut size = map(scratch.as_mut_ptr(), (scratch.len() * 2).try_into().ok()?);
            if size <= 0 {
                size = map(null_mut(), 0);
                if size <= 0 {
                    return None;
                }
                scratch.resize((size as usize).div_ceil(2), 0);
                if map(scratch.as_mut_ptr(), size) != size {
                    return None;
                }
            }
            // SAFETY: the API initialized size bytes, and scratch owns the
            // allocation for the entire synchronous copy.
            let bytes =
                unsafe { std::slice::from_raw_parts(scratch.as_ptr().cast::<u8>(), size as usize) };
            result.bytes.extend_from_slice(bytes);
        }
        result.offsets.push(result.bytes.len());
        Some(result)
    }

    fn get(&self, index: usize) -> &[u8] {
        &self.bytes[self.offsets[index]..self.offsets[index + 1]]
    }
}

fn direction(order: Ordering, descending: bool) -> Ordering {
    if descending {
        order.reverse()
    } else {
        order
    }
}

/// Partition directories once, preserving existing order so the common case
/// of already sorted files remains a linear scan even in a flat projection.
fn directories_first(source: &impl Rows, ids: &mut [usize]) -> usize {
    let head = ids.iter().take_while(|&&id| source.is_dir(id)).count();
    let Some(first) = ids[head..].iter().position(|&id| source.is_dir(id)) else {
        return head;
    };
    let mut files = ids[head..head + first].to_vec();
    let mut dirs = head;
    for i in head + first..ids.len() {
        let id = ids[i];
        if source.is_dir(id) {
            ids[dirs] = id;
            dirs += 1;
        } else {
            files.push(id);
        }
    }
    ids[dirs..].copy_from_slice(&files);
    dirs
}

/// Reuse the projection's Windows collation for a broad subset. Restrict
/// this to a single group that still needs locale keys. An ASCII-only
/// subset of a mixed listing must instead use the ASCII comparator.
pub(crate) fn reuse_name_order(source: &impl Rows, order: &[usize], hits: &mut [usize]) -> bool {
    if hits.len() < 2
        || hits.len() < order.len().div_ceil(16)
        || source.is_dir(order[0])
        || hits.iter().all(|&id| source.leaf(id).is_ascii())
    {
        return false;
    }
    // Row IDs are dense for a whole archive but may be sparse in a folder.
    // Cap scratch space at the size of the output vector in either case.
    let words = hits.iter().max().unwrap() / 64 + 1;
    if words > hits.len() {
        return false;
    }
    let mut included = vec![0_u64; words];
    for &id in hits.iter() {
        included[id / 64] |= 1 << (id % 64);
    }
    let mut write = 0;
    for &id in order {
        if included
            .get(id / 64)
            .is_some_and(|word| word & (1 << (id % 64)) != 0)
        {
            hits[write] = id;
            write += 1;
        }
    }
    debug_assert_eq!(write, hits.len());
    true
}

/// The exact lookup index has already sorted this slice by bytes. If the
/// *only* difference is a fixed-width ASCII serial number, that order is
/// also the display order. Check every suffix, including leading zeroes.
fn serial_siblings<'a>(ids: &[usize], leaf: impl Fn(usize) -> &'a str) -> bool {
    let [first, rest @ ..] = ids else {
        return true;
    };
    let name = leaf(*first);
    let prefix = name.trim_end_matches(|c: char| c.is_ascii_digit());
    prefix.len() < name.len()
        && rest.iter().all(|&id| {
            let next = leaf(id);
            next.len() == name.len()
                && next.starts_with(prefix)
                && next.as_bytes()[prefix.len()..]
                    .iter()
                    .all(u8::is_ascii_digit)
        })
}

/// Sibling directories share the ordinary name order. Use borrowed index
/// labels before the Archive has a cursor, history or visible projection.
pub(crate) fn siblings(index: &crate::index::Index, ids: &mut [usize]) {
    if ids.len() < 2 || serial_siblings(ids, |id| index.leaf(id)) {
        return;
    }
    name_order(
        ids,
        false,
        false,
        false,
        |id| index.leaf(id),
        |id| index.path(id),
    );
}

fn by_name(source: &impl Rows, ids: &mut [usize], descending: bool, flat: bool, narrowed: bool) {
    name_order(
        ids,
        descending,
        flat,
        narrowed,
        |id| source.leaf(id),
        |id| source.describe(id).name,
    );
}

fn name_order<'a>(
    ids: &mut [usize],
    descending: bool,
    flat: bool,
    narrowed: bool,
    leaf: impl Fn(usize) -> &'a str,
    full: impl Fn(usize) -> &'a str,
) {
    if ids.len() < 2 {
        return;
    }
    let ascii = ids.iter().all(|&id| leaf(id).is_ascii());
    if narrowed && !ascii {
        return;
    }
    let ties = |a, b| {
        let (a, b) = (full(a), full(b));
        filename(a, b, flat).then_with(|| a.cmp(b))
    };
    let keys = if ascii {
        None
    } else {
        Keys::build(ids, flat, &leaf)
    };
    if let Some(keys) = keys {
        let mut order: Vec<_> = (0..ids.len()).collect();
        order.sort_unstable_by(|&ia, &ib| {
            let order = keys
                .get(ia)
                .cmp(keys.get(ib))
                .then_with(|| ties(ids[ia], ids[ib]));
            direction(order, descending).then_with(|| ids[ia].cmp(&ids[ib]))
        });
        for i in &mut order {
            *i = ids[*i];
        }
        ids.copy_from_slice(&order);
    } else {
        // Native listings often contain long ordered runs split by one path.
        ids.sort_by(|&a, &b| {
            let order = filename(leaf(a), leaf(b), flat).then_with(|| ties(a, b));
            direction(order, descending).then_with(|| a.cmp(&b))
        });
    }
}

/// Decorate once and sort compact keys. Most size comparisons don't need to
/// consult path strings, Windows collation or entry metadata at all.
fn by_key<T>(
    source: &impl Rows,
    ids: &mut [usize],
    descending: bool,
    flat: bool,
    narrowed: bool,
    key: impl Fn(usize) -> Option<T>,
    cmp: impl Fn(&T, &T) -> Ordering,
) {
    let mut keyed: Vec<_> = ids.iter().map(|&i| (key(i), i)).collect();
    let compare = |a: &Option<T>, b: &Option<T>| match (a, b) {
        (Some(a), Some(b)) => direction(cmp(a, b), descending),
        _ => a.is_none().cmp(&b.is_none()),
    };
    if !narrowed {
        keyed.sort_by(|a, b| compare(&a.0, &b.0));
    }
    let mut start = 0;
    for (i, (_, id)) in keyed.iter().enumerate() {
        ids[i] = *id;
        if i + 1 == keyed.len() || compare(&keyed[i].0, &keyed[i + 1].0) != Ordering::Equal {
            if i > start {
                by_name(source, &mut ids[start..=i], descending, flat, narrowed);
            }
            start = i + 1;
        }
    }
}

/// A narrowed projection preserves primary keys and already has directories
/// first. Only name ties can change order, and only when their final non-ASCII
/// leaf disappears. Each primary key has its own set of ties.
#[derive(Clone, Copy, Default)]
pub(crate) struct RemovedNames {
    directories: bool,
    files: bool,
}

impl RemovedNames {
    pub fn record(&mut self, source: &impl Rows, id: usize) {
        let changed = if source.is_dir(id) {
            &mut self.directories
        } else {
            &mut self.files
        };
        if !*changed {
            *changed = !source.leaf(id).is_ascii();
        }
    }
}

pub(crate) fn sort(
    source: &impl Rows,
    ids: &mut [usize],
    column: Column,
    descending: bool,
    flat: bool,
    removed: Option<RemovedNames>,
) {
    if ids.len() < 2 {
        return;
    }
    let narrowed = removed.is_some();
    let (split, check_dirs, check_files) = if let Some(removed) = removed {
        if !removed.directories && !removed.files {
            return;
        }
        (
            ids.partition_point(|&id| source.is_dir(id)),
            removed.directories,
            removed.files,
        )
    } else {
        (directories_first(source, ids), true, true)
    };
    let (dirs, files) = ids.split_at_mut(split);
    for (part, check) in [(dirs, check_dirs), (files, check_files)] {
        if !check || part.len() < 2 {
            continue;
        }
        if narrowed
            && column != Column::Name
            && part
                .iter()
                .filter(|&&id| source.leaf(id).is_ascii())
                .nth(1)
                .is_none()
        {
            continue;
        }
        match column {
            Column::Name => by_name(source, part, descending, flat, narrowed),
            Column::Size | Column::PackedSize => by_key(
                source,
                part,
                descending,
                flat,
                narrowed,
                |id| {
                    let row = source.describe(id);
                    if column == Column::Size {
                        row.size
                    } else {
                        row.packed_size
                    }
                },
                Ord::cmp,
            ),
            Column::Encrypted => by_key(
                source,
                part,
                descending,
                flat,
                narrowed,
                |id| Some(source.describe(id).encrypted),
                Ord::cmp,
            ),
            Column::Modified | Column::Created | Column::Accessed => by_key(
                source,
                part,
                descending,
                flat,
                narrowed,
                |id| timestamp(source.describe(id).text(column)),
                Ord::cmp,
            ),
            Column::Type => by_key(
                source,
                part,
                descending,
                flat,
                narrowed,
                |id| Some(source.describe(id).type_group()),
                |a, b| filename(a.0, b.0, false).then_with(|| a.1.cmp(&b.1)),
            ),
            _ => by_key(
                source,
                part,
                descending,
                flat,
                narrowed,
                |id| {
                    let text = source.describe(id).text(column);
                    (!text.is_empty()).then_some(text)
                },
                |a, b| filename(a, b, false),
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serials_require_identical_prefix_digits_and_width_for_every_folder() {
        let serials = |values: [&str; 3]| serial_siblings(&[0, 1, 2], |id| values[id]);
        assert!(serials(["资料-000", "资料-101", "资料-999"]));
        assert!(serials(["001", "002", "101"]));
        assert!(!serials(["资料-00", "资料-100", "资料-99"]));
        assert!(!serials(["资料-01", "资料-1A", "资料-99"]));
        assert!(!serials(["资料-01", "资料-22", "附件-33"]));
        assert!(!serials(["A01", "A03", "a04"]));
        assert!(!serials(["无编号", "无编号2", "无编号3"]));
        assert!(!serials(["001", "003", "６"]));
    }

    #[test]
    fn decimal_runs_do_not_round_or_overflow() {
        assert!(filename("item10", "item2", true).is_gt());
        assert!(filename("item10", "item2", false).is_lt());
        assert!(filename("item000000000000000000000005", "ITEM4", true).is_gt());
        assert!(filename(
            "item99999999999999999999999",
            "item100000000000000000000000",
            true
        )
        .is_lt());
    }
}

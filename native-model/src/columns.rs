use chrono::{DateTime, Local, NaiveDate, NaiveDateTime, TimeZone, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Column {
    #[default]
    Name,
    PackedSize,
    Size,
    Type,
    Modified,
    Created,
    Accessed,
    Crc,
    Method,
    Encrypted,
    Attributes,
    Comment,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize)]
pub struct ColumnSpec {
    pub id: Column,
    pub width: u16,
    pub visible: bool,
}

impl Column {
    pub const ALL: [Self; 12] = [
        Self::Name,
        Self::PackedSize,
        Self::Size,
        Self::Type,
        Self::Modified,
        Self::Created,
        Self::Accessed,
        Self::Crc,
        Self::Method,
        Self::Encrypted,
        Self::Attributes,
        Self::Comment,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Name => "名称",
            Self::PackedSize => "压缩后",
            Self::Size => "大小",
            Self::Type => "类型",
            Self::Modified => "修改日期",
            Self::Created => "创建日期",
            Self::Accessed => "访问日期",
            Self::Crc => "CRC",
            Self::Method => "压缩方法",
            Self::Encrypted => "加密",
            Self::Attributes => "属性",
            Self::Comment => "注释",
        }
    }

    pub const fn spec(self) -> ColumnSpec {
        let width = match self {
            Self::Name => 280,
            Self::Size | Self::PackedSize => 104,
            Self::Type => 94,
            Self::Modified | Self::Created | Self::Accessed => 160,
            Self::Crc => 110,
            Self::Method => 150,
            Self::Encrypted => 90,
            Self::Attributes => 120,
            Self::Comment => 200,
        };
        let visible = matches!(
            self,
            Self::Name | Self::PackedSize | Self::Size | Self::Type | Self::Modified
        );
        ColumnSpec {
            id: self,
            width,
            visible,
        }
    }
}

/// Import v0.18 column preferences. Retain unknown settings elsewhere; a
/// missing or malformed column must not make the filename inaccessible.
pub fn columns(value: &Value) -> Vec<ColumnSpec> {
    let mut result = Vec::<ColumnSpec>::with_capacity(Column::ALL.len());
    if let Some(arr) = value.as_array() {
        for item in arr {
            let Some(key) = item.get("id").and_then(Value::as_str) else {
                continue;
            };
            let Ok(id) = Column::deserialize(Value::String(key.to_owned())) else {
                continue;
            };
            if result.iter().any(|item| item.id == id) {
                continue;
            }
            let width = item
                .get("width")
                .and_then(|v| v.as_f64().or_else(|| v.as_str()?.parse::<f64>().ok()))
                .filter(|n| n.is_finite())
                .map_or(id.spec().width, |n| n.round().clamp(64., 800.) as u16);
            let visible =
                id == Column::Name || item.get("visible").and_then(Value::as_bool) == Some(true);
            result.push(ColumnSpec { id, width, visible });
        }
    }
    for id in Column::ALL {
        if !result.iter().any(|item| item.id == id) {
            result.push(id.spec());
        }
    }
    result
}

fn parse_naive(value: &str) -> Option<NaiveDateTime> {
    match value.as_bytes().get(10) {
        Some(b' ') => NaiveDateTime::parse_from_str(value, "%Y-%m-%d %H:%M:%S%.f").ok(),
        Some(b'T') => NaiveDateTime::parse_from_str(value, "%Y-%m-%dT%H:%M:%S%.f").ok(),
        None => NaiveDate::parse_from_str(value, "%Y-%m-%d")
            .ok()?
            .and_hms_opt(0, 0, 0),
        _ => None,
    }
}

pub(crate) fn timestamp(value: &str) -> Option<DateTime<Utc>> {
    if value.is_empty() {
        return None;
    }
    if let Some(text) = value.strip_suffix('Z') {
        return Some(parse_naive(text)?.and_utc());
    }
    if let Some(time) = parse_naive(value) {
        return Some(Local.from_local_datetime(&time).earliest()?.to_utc());
    }
    DateTime::parse_from_rfc3339(value)
        .ok()
        .map(|time| time.to_utc())
}

/// The destination side of an extraction preview is a Unix millisecond
/// timestamp. Use the same local wall-clock format as the archive column.
pub fn display_timestamp_millis(millis: i64) -> Option<String> {
    DateTime::<Utc>::from_timestamp_millis(millis).map(|time| {
        time.with_timezone(&Local)
            .format("%Y-%m-%d %H:%M:%S")
            .to_string()
    })
}

/// Localize the Windows engine's UTC timestamps at display time only.
/// Old plain local timestamps and opaque format-specific strings survive.
pub fn display_time(value: &str) -> String {
    if value.len() >= 20 && value.ends_with('Z') {
        if let Some(time) = timestamp(value) {
            return time
                .with_timezone(&Local)
                .format("%Y-%m-%d %H:%M:%S")
                .to_string();
        }
    }
    value.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conflict_timestamp_matches_the_local_archive_column() {
        assert_eq!(
            display_timestamp_millis(0),
            Some(display_time("1970-01-01T00:00:00Z"))
        );
        assert_eq!(display_timestamp_millis(i64::MAX), None);
    }

    #[test]
    fn migrate_column_order_bounds_and_missing_dates() {
        let saved = serde_json::json!([
            {"id":"comment","width":890,"visible":true},
            {"id":"comment","width":200,"visible":false},
            {"id":"name","width":"12","visible":false},
            {"id":"modified","width":"239.8","visible":true},
            {"id":"bogus","width":200}
        ]);
        let layout = columns(&saved);
        assert_eq!(layout.len(), 12);
        assert_eq!(
            layout[0],
            ColumnSpec {
                id: Column::Comment,
                width: 800,
                visible: true
            }
        );
        assert_eq!(
            layout[1],
            ColumnSpec {
                id: Column::Name,
                width: 64,
                visible: true
            }
        );
        assert_eq!(layout[2].width, 240);
        assert!(
            !layout
                .iter()
                .find(|c| c.id == Column::Created)
                .unwrap()
                .visible
        );
        assert_eq!(columns(&serde_json::to_value(&layout).unwrap()), layout);
        assert_eq!(
            columns(&Value::Null).iter().filter(|c| c.visible).count(),
            5
        );
    }

    #[test]
    fn utc_display_keeps_subsecond_sort_precision_and_plain_local_strings() {
        let first = "2026-11-07 18:00:00.3370638Z";
        let later = "2026-11-07 18:00:00.3370639Z";
        assert!(timestamp(first).unwrap() < timestamp(later).unwrap());
        assert_eq!(display_time(first).len(), 19);
        assert_eq!(display_time(first), display_time(later));
        for local in ["", "invalid", "2020-01-02 03:04:05.125", "invalidZ"] {
            assert_eq!(display_time(local), local);
        }
    }
}

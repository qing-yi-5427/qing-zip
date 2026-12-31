//! Translate the decision a person needs to make. Preserve the engine
//! diagnostic separately and use its original form for operation policy.
use super::{caption, leaf};

/// A zero count after an incomplete rollback is not proof of an empty
/// destination. All windows use the same distinction, including cancellation.
pub fn partial_output(partial: &qzip_core::engine::PartialOutput) -> String {
    let location = if partial.destination.is_empty() {
        "目标目录".to_owned()
    } else {
        caption(&partial.destination)
    };
    if partial.cleanup_incomplete && partial.retained == 0 {
        let location = if partial.destination.is_empty() {
            location
        } else {
            format!("“{location}”")
        };
        return format!("清理未完成，无法确认剩余文件数量。重试前请检查{location}。");
    }
    let mut note = format!("已有 {} 项保留在 {location}。", partial.retained);
    if partial.cleanup_incomplete {
        note.push_str("部分临时输出仍需检查。");
    }
    note
}

/// File and listing constraints can affect a perfectly healthy archive.
/// Match only a complete diagnosis or the trailing numeric OS diagnostic,
/// independent of the Windows display language. Keep multi-line receipts
/// (including incomplete cleanup and retained outputs) in plain view.
pub fn environment_hint(raw: &str) -> Option<&'static str> {
    let raw = raw.trim();
    if raw.contains(['\r', '\n']) {
        return None;
    }
    let text = raw.strip_prefix("Error: ").unwrap_or(raw);
    if let Some((_, code)) = text
        .strip_suffix(')')
        .and_then(|s| s.rsplit_once("(os error "))
    {
        return Some(match code {
            "2" | "3" => "找不到文件或文件夹。请确认位置和名称后重试。",
            "5" => "没有访问权限。请检查文件和所在文件夹的权限后重试。",
            "32" | "33" => "文件正被占用。请关闭使用它的程序后重试。",
            "39" | "112" => "磁盘空间不足。请检查临时目录和目标磁盘的剩余空间后重试。",
            "80" | "183" => "目标已存在同名项目。请更换名称或保存位置。",
            "206" => "文件名或路径过长。请缩短名称或把文件放在较浅的目录中。",
            _ => return None,
        });
    }
    match text.to_ascii_lowercase().as_str() {
        "rar directory exceeds supported entry limit"
        | "engine listing exceeds supported entry limit" => {
            Some("归档条目数超出支持上限，无法完整读取目录。")
        }
        "rar directory exceeds supported metadata limit"
        | "engine listing exceeds supported metadata limit"
        | "engine listing record exceeds supported limit"
        | "engine listing exceeds supported limit" => {
            Some("归档目录信息超出支持上限，无法完整读取。")
        }
        _ => None,
    }
}

pub fn guidance(raw: &str) -> Option<String> {
    let raw = raw.trim();
    let text = raw.strip_prefix("Error: ").unwrap_or(raw);
    let tail = |start: &str| {
        text.strip_prefix(start)
            .map(str::trim)
            .filter(|path| !path.is_empty())
            .map(|path| caption(leaf(path)))
    };
    if let Some(name) = tail("input missing:") {
        return Some(format!(
            "找不到来源“{name}”。请确认文件位置，或从列表中移除后重试。"
        ));
    }
    if let Some(name) = tail("open the first archive volume:") {
        return Some(format!("请打开同一目录中的首卷“{name}”。"));
    }
    if let Some(name) = tail("missing archive volume:") {
        return Some(format!(
            "缺少分卷“{name}”。请把所有分卷放在同一文件夹后重试。"
        ));
    }
    if let Some(name) = tail("archive volumes may be incomplete after:") {
        return Some(format!(
            "目前只找到“{name}”及之前的分卷。请确认后续分卷已下载完整。"
        ));
    }
    if let Some(name) = tail("destination conflict: output parent is a file:") {
        return Some(format!(
            "需要创建文件夹，但“{name}”是已有文件。请选择其他位置。"
        ));
    }
    if let Some(name) = tail("destination conflict:") {
        return Some(format!(
            "目标位置已有同名项目“{name}”。请选择其他位置，或更改同名处理方式。"
        ));
    }
    if let Some(name) = tail("duplicate or case-colliding archive names:") {
        return Some(format!(
            "多个条目在 Windows 上都将保存为“{name}”。请先在来源系统中改名并重新打包。"
        ));
    }
    let lower = text.to_ascii_lowercase();
    let message = match lower.as_str() {
        "operation cancelled" | "operation cancelled." => "已取消任务。",
        "iso creation exceeded one hour" => {
            "生成 ISO 镜像超过一小时，已停止。请检查来源大小和磁盘空间。"
        }
        "iso output already exists" => "目标位置已有同名文件。请更换 ISO 文件名或保存位置。",
        "rar archive is missing a required volume" => {
            "缺少必要分卷。请把所有分卷放在同一文件夹后重试。"
        }
        "password required for encrypted archive" => "此压缩包已加密。请输入密码后重试。",
        "incorrect password or damaged encrypted archive"
        | "incorrect password or damaged encrypted archive." => {
            "密码不正确，或加密压缩包已损坏。请核对密码和文件来源。"
        }
        s if s.starts_with("zipcrypto passwords must use ascii") => {
            "ZipCrypto 只支持基本英文字符。请改用 AES-256，或更换密码。"
        }
        s if s.starts_with("zip member name conflicts") => {
            "压缩包内有同名条目。请在归档窗口检查编号后再解压。"
        }
        s if s.starts_with("unsafe archive path") => {
            "包内有无法安全保存的路径。请让发送者检查文件名后重新打包。"
        }
        s if s.starts_with("repair requires a new output path") => {
            "这个位置已有文件。请更换修复包的名称或保存位置，原文件已保留。"
        }
        s if s.starts_with("no crc-valid recoverable local records") => {
            "没有找到通过校验的条目，未生成修复包。如有加密，请核对密码或重新获取原包。"
        }
        "repair input exceeds byte limit" | "repair input too large" => {
            "文件超出 ZIP 修复的大小限制。请尝试从原始来源获取完整副本。"
        }
        "repair verification work limit exceeded"
        | "repair local record candidate limit exceeded" => {
            "已达到安全检查上限，恢复已停止。请重新获取原包。"
        }
        s if s.starts_with("archive crc verification failed") => {
            "压缩包校验未通过。请重新下载或向发送者索取完整文件。"
        }
        s if s.starts_with("selected archive entries were not found") => {
            "找不到所选条目。请刷新压缩包并重新选择。"
        }
        s if s.starts_with("single-stream format requires exactly one regular file") => {
            "此格式只支持一个普通文件。压缩文件夹时请使用 ZIP、7z 或 TAR.GZ。"
        }
        s if s.starts_with("output archive already exists")
            || s.starts_with("output exists:")
            || s.starts_with("output volume already exists")
            || s.starts_with("iso output already exists")
            || s.starts_with("output already exists") =>
        {
            "目标已存在同名文件。请核对名称，或更换保存位置后重试。"
        }
        s if s.starts_with("commit private output:") && s.ends_with("(os error 5)") => {
            "无法写入目标。请检查写入权限，关闭占用文件的程序，或换一个保存位置。"
        }
        s if s.starts_with("写回失败")
            && s.ends_with("parent archive or its member changed since opening") =>
        {
            "外层压缩包或其中的文件已改变。请从有未保存更改的标签另存副本。"
        }
        s if s.starts_with("写回失败")
            && s.contains("已保留")
            && s.ends_with("operation cancelled") =>
        {
            "写回已取消。内层工作副本已保留，可重试或另存为。"
        }
        s if s.starts_with("archive engine failed (") => {
            if s.contains("wrong password") || s.contains("incorrect password") {
                "无法使用当前密码读取文件。请核对密码和压缩包是否完整。"
            } else if s.contains("unexpected end") || s.contains("missing volume") {
                "归档可能不完整。请核对文件大小和所有分卷。"
            } else if s.contains("crc failed") || s.contains("data error") {
                "读取时发现数据错误。请检查密码，或重新获取完整的压缩包。"
            } else if s.contains("cannot open") || s.contains("can not open") {
                "无法打开压缩包。请确认格式、分卷和文件内容完整。"
            } else {
                "归档引擎未能完成操作。请展开技术信息核对原因和受影响的文件。"
            }
        }
        _ => environment_hint(text)?,
    };
    Some(message.into())
}

/// Logs may contain arbitrary filenames. Keep diagnostic line breaks, but
/// do not allow direction controls to disguise the extension of a path.
pub fn diagnostic(raw: &str) -> String {
    raw.lines().map(caption).collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
    use super::{diagnostic, guidance, partial_output};

    #[test]
    fn iso_timeout_is_distinct_from_cancellation_and_output_conflicts() {
        assert!(
            guidance("ISO creation exceeded one hour")
                .unwrap()
                .contains("一小时")
        );
        assert!(
            guidance("ISO output already exists")
                .unwrap()
                .contains("同名")
        );
        assert_eq!(
            guidance("operation cancelled").as_deref(),
            Some("已取消任务。")
        );
    }

    #[test]
    fn failed_rollback_preserves_the_location_without_claiming_zero_files() {
        let mut partial = qzip_core::engine::PartialOutput {
            destination: r"X:\example".into(),
            retained: 0,
            cleanup_incomplete: true,
        };
        let message = partial_output(&partial);
        assert!(message.contains(r"X:\example"));
        assert!(message.contains("无法确认"));
        assert!(!message.contains("0 项"));
        partial.destination.clear();
        assert!(partial_output(&partial).contains("检查目标目录"));
        partial.retained = 3;
        assert!(partial_output(&partial).contains("已有 3 项保留"));
        assert!(partial_output(&partial).contains("临时输出"));
    }

    #[test]
    fn volume_help_and_conflict_help_keep_distinct_decisions() {
        assert!(
            guidance(r"missing archive volume: C:\case\a.003")
                .unwrap()
                .contains("a.003")
        );
        assert!(
            guidance("open the first archive volume: a.001")
                .unwrap()
                .contains("首卷")
        );
        assert!(
            guidance("destination conflict: output parent is a file: a")
                .unwrap()
                .contains("文件夹")
        );
        assert!(
            guidance("destination conflict: a")
                .unwrap()
                .contains("同名")
        );
        assert!(guidance("未知错误").is_none());
    }
    #[test]
    fn local_diagnostics_do_not_suggest_archive_damage() {
        for (sample, hint) in [
            ("系统找不到指定的文件。 (os error 2)", "找不到"),
            (
                "Error: The system cannot find the path specified. (os error 3)",
                "位置",
            ),
            ("拒绝访问。 (os error 5)", "权限"),
            ("open input: cannot access the file (os error 32)", "占用"),
            ("Unable to read file (os error 33)", "占用"),
            ("no space (os error 39)", "空间"),
            ("磁盘已满 (os error 112)", "空间"),
            ("exists (os error 80)", "同名"),
            ("exists (os error 183)", "同名"),
            ("name (os error 206)", "过长"),
            ("RAR directory exceeds supported entry limit", "条目数"),
            ("engine listing exceeds supported entry limit", "条目数"),
            (
                "engine listing exceeds supported metadata limit",
                "目录信息",
            ),
            ("engine listing record exceeds supported limit", "目录信息"),
            ("engine listing exceeds supported limit", "目录信息"),
            ("RAR directory exceeds supported metadata limit", "目录信息"),
        ] {
            assert!(super::environment_hint(sample).unwrap().contains(hint));
            assert!(guidance(sample).unwrap().contains(hint));
        }
        for sample in [
            "archive CRC verification failed",
            "missing archive volume: a.003",
            "prefix (os error 2).zip",
            "bad (os error 320)",
            "已保留结果\nerror (os error 5)",
        ] {
            assert!(super::environment_hint(sample).is_none());
        }
    }

    #[test]
    fn display_filenames_do_not_borrow_direction_or_other_lines() {
        let title = guidance("input missing: work/假\u{202e}名.txt").unwrap();
        assert!(!title.contains('\u{202e}') && !title.contains("work/"));
        assert_eq!(diagnostic("a\r\nb\u{202e}"), "a\nb�");
    }
}

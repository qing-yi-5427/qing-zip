//! Present the engine's live declaration, including machine-wide restrictions.
//! A successful query with no runtime is not evidence that formats are usable.
use super::*;

#[derive(Debug, PartialEq, Eq)]
enum Availability {
    Missing,
    Restricted,
    Ready,
}

fn availability(receipt: &Value) -> Availability {
    if receipt["engine"]["available"] != true {
        Availability::Missing
    } else if receipt["machine_format_policy"] == true {
        Availability::Restricted
    } else {
        Availability::Ready
    }
}

fn formats(items: &Value) -> Vec<String> {
    items
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(|s| match s {
            "zipx (supported methods)" => "zipx（部分算法）".to_owned(),
            "ZealFS v1 (direct image)" => "ZealFS v1（直接镜像）".to_owned(),
            ".NET single-file bundle (uncompressed)" => ".NET 单文件包（未压缩）".to_owned(),
            "iso (Windows IMAPI2FS)" => "iso（Windows IMAPI2FS）".to_owned(),
            "lzh (LH7)" => "lzh（LH7）".to_owned(),
            other => caption(other),
        })
        .collect()
}

pub(super) fn append(f: &mut Form, receipt: &Value) {
    let engine = &receipt["engine"];
    let state = availability(receipt);
    if state == Availability::Missing {
        f.warn("没有找到可用的归档引擎。请从完整的安装包或便携包恢复 runtime 文件夹。");
        if receipt["machine_format_policy"] == true {
            f.note("这台电脑设置了归档格式策略。请核对允许使用的引擎。");
        }
        return;
    }
    let backend = engine["backend"].as_str().unwrap_or_default();
    let version = engine["version"].as_str().unwrap_or_default();
    let name = match version {
        "bundled 26.06 or installed fallback" | "" => caption(backend),
        _ => format!("{}    {}", caption(backend), caption(version)),
    };
    f.pair("当前引擎", name);
    if state == Availability::Restricted {
        f.note("这台电脑设置了归档格式策略。可用格式及内层压缩方法由引擎按策略检查。");
    } else {
        if backend == "7-Zip" {
            f.note("正在使用备用引擎。部分扩展格式和压缩方法需要完整的 NanaZip 运行组件。");
        }
        let supports_sfx = |key: &str| {
            engine[key]
                .as_array()
                .is_some_and(|items| items.iter().any(|s| s == "sfx"))
        };
        if supports_sfx("read_formats") && !supports_sfx("write_formats") {
            f.warn("目前只能读取自解压包。要创建自解压包，请从完整安装包或便携包恢复 runtime/7zip/7z.sfx。");
        }
        for (key, label) in [("read_formats", "可读取"), ("write_formats", "可创建")] {
            let text = formats(&engine[key]);
            if !text.is_empty() {
                f.add(Part::Formats(label.into(), text));
            }
        }
        f.section("使用限制");
        f.note(
            "RAR 仅支持读取和恢复。ZIPX 支持部分压缩方法。创建 LZH 时使用 LH7，不支持分卷或密码。",
        );
        f.note("解压选中项时，部分格式仍需校验整包，并预留容纳全部内容的临时空间。");
        f.note("只解压未加密文件，无法确认其余加密文件是否完好。请用“检查”验证整包。");
        f.note("修复 ZIP 只能取回通过校验的内容。普通 Brotli 流没有内置校验值。");
    }
    f.check("engine-details", "查看引擎路径与技术说明", false);
    f.show_when("engine-details", |f| {
        if let Some(path) = engine["engine"].as_str().filter(|s| !s.is_empty()) {
            f.pair("引擎路径", caption(path));
        }
        for entry in engine["limitations"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            f.note(caption(entry));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::{Availability, availability, formats};
    use serde_json::json;

    #[test]
    fn missing_and_restricted_engines_never_advertise_normal_capabilities() {
        let mut receipt = json!({"engine":{"available":false,"read_formats":["zip"]}});
        assert_eq!(availability(&receipt), Availability::Missing);
        receipt["engine"]["available"] = true.into();
        assert_eq!(availability(&receipt), Availability::Ready);
        receipt["machine_format_policy"] = true.into();
        assert_eq!(availability(&receipt), Availability::Restricted);
        receipt["engine"]["available"] = false.into();
        assert_eq!(availability(&receipt), Availability::Missing);
    }

    #[test]
    fn retain_format_qualifications_and_unknown_new_engine_entries() {
        assert_eq!(
            formats(&json!(["7z", "zipx (supported methods)", "custom"])),
            ["7z", "zipx（部分算法）", "custom"]
        );
    }
}

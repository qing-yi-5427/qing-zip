//! The engine uses the same message field for stage notices and file names.
//! Translate only fixed notices at the sites that produce them.
use qzip_core::engine::Progress;

pub(super) fn message(progress: &Progress) -> Option<&str> {
    let text = progress.message.as_str();
    if text.is_empty() {
        return None;
    }
    // report_files and report_decoding attach a member name and quantities.
    if progress.work.is_some() {
        return Some(text);
    }
    Some(match (progress.phase.as_str(), text) {
        ("listing", "Identifying archive directory") => return None,
        ("listing", "Reading archive directory") => "正在读取压缩包目录",
        ("listing", "Reading archive entries") => "正在读取压缩包条目",
        ("listing", "Checking archive with its format handler") => "正在核对压缩包格式",
        ("decoding", "Opening encrypted archive header") => "正在读取加密文件头",
        ("decoding", "Verifying all archive entries") => "正在校验压缩包内容",
        ("decoding", "Verifying archive and staging files") => "正在校验压缩包并暂存文件",
        ("decoding", "Verifying complete archive in bounded memory") => "正在校验全部内容",
        ("decoding", "Verifying complete solid archive in bounded memory") => {
            "正在校验固实压缩包的全部内容"
        }
        ("decoding", "Decoding RAR into temporary storage on the output volume") => {
            "正在将 RAR 解压到目标磁盘的临时目录"
        }
        ("decoding", "Decoding RAR into the system temporary directory") => {
            "正在将 RAR 解压到系统临时目录"
        }
        ("decoding", "Decoding archive into temporary storage") => "正在解压到临时目录",
        ("decompressing", "Reading compressed TAR stream") => "正在读取压缩的 TAR 数据",
        ("compressing", "Creating archive") => "正在创建压缩包",
        ("compressing", "Creating TAR archive") => "正在创建 TAR 归档",
        ("compressing", "Creating compressed TAR stream") => "正在压缩 TAR 数据",
        ("compressing", "Creating ZIPX with XZ compression") => "正在用 XZ 创建 ZIPX 压缩包",
        ("updating", "Updating a temporary archive copy") => "正在更新压缩包的临时副本",
        ("comment", "Updating archive comment") => "正在更新压缩包注释",
        ("testing", "Checking archive integrity") => "正在检查压缩包完整性",
        ("checksum", "Calculating file checksums") => "正在计算文件校验值",
        ("complete", "Archive directory ready") => "压缩包目录已就绪",
        ("complete", "Stream metadata ready") => "已读取数据流信息",
        ("complete", "Archive comment updated") => "压缩包注释已更新",
        ("complete", "Archive created") => "压缩包已创建",
        ("complete", "Archive updated") => "压缩包已更新",
        ("complete", "Extraction complete") => "解压完成",
        ("complete", "Archive integrity verified") => "压缩包完整性检查通过",
        ("complete", "File checksums ready") => "文件校验值已就绪",
        _ => text,
    })
}

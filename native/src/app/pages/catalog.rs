//! Keep search terms and activation order identical for keyboard and mouse.
pub(super) struct Tool(
    pub(super) &'static str,
    pub(super) &'static str,
    pub(super) &'static str,
    pub(super) &'static str,
);

// Include the searchable descriptions from 0.18, even though the compact
// list only renders titles. Store keywords in the same form as normalize().
pub(super) const TOOLS: &[(&str, &[Tool])] = &[
    (
        "压缩与文件",
        &[
            Tool(
                "batch",
                "tasks",
                "批量处理",
                "批量解压与检查 批量检查完整性或解压 测试 续跑 多任务",
            ),
            Tool(
                "deep-batch",
                "layers",
                "批量深度解压",
                "自动识别并展开多层压缩包 嵌套 递归",
            ),
            Tool(
                "profiles",
                "sliders",
                "压缩预设",
                "保存并复用常用压缩参数 模板 设置",
            ),
            Tool(
                "files",
                "dual",
                "双栏文件管理",
                "本地 文件夹 复制 移动 文件管理器",
            ),
            Tool(
                "split",
                "split",
                "分割文件",
                "file-split 分卷 切分 拆分 parts 将大文件分成多个独立小文件",
            ),
            Tool(
                "join",
                "merge",
                "合并文件",
                "file-combine 分卷 合并 001 parts 按卷序还原分割的文件",
            ),
        ],
    ),
    (
        "检查与恢复",
        &[
            Tool(
                "hash",
                "hash",
                "文件校验值",
                "checksum-tool 计算校验值 计算文件或文件夹的 sha256、md5 等哈希值 sha1 sha512 crc32 crc64 blake2 blake3 hash 散列 摘要 比对",
            ),
            Tool(
                "manifest",
                "list",
                "核对 SHA-256 清单",
                "checksum-manifest sha256sum 验证 sha256 清单 按清单核对目录中的文件并列出差异 校验清单 核验 检查 文件差异",
            ),
            Tool(
                "repair",
                "repair",
                "修复 ZIP",
                "repair-tool 从 zip 或 zipx 恢复可读文件 损坏 修复 压缩包",
            ),
            Tool(
                "rar",
                "repair-volume",
                "恢复 RAR",
                "recovery-rar-tool 使用恢复卷或包内恢复记录 分卷 缺卷 补卷 损坏 修复 rev rr",
            ),
            Tool(
                "recovery",
                "history",
                "恢复目录",
                "深度 解压 清理 暂停 任务",
            ),
            Tool("copies", "edit", "编辑副本", "找回 外部 文件 另存 备份"),
        ],
    ),
    (
        "系统与引擎",
        &[
            Tool(
                "vault",
                "lock",
                "密码本",
                "password-book 添加和管理解压密码 保存管理 备注 解压密码本",
            ),
            Tool(
                "sessions",
                "create",
                "编辑中的文件",
                "会话 嵌套 内层 外部 保存",
            ),
            Tool(
                "associations",
                "linked-file",
                "文件关联",
                "文件关联设置 选择注册格式并设置默认应用 默认程序",
            ),
            Tool(
                "shell",
                "mouse",
                "右键菜单",
                "shell-settings 管理文件和文件夹的右键操作 资源管理器 右键设置 上下文菜单",
            ),
            Tool(
                "capabilities",
                "info",
                "格式支持",
                "引擎 可用 读写 功能 支持的格式 查看可读取和创建的压缩格式 rar rar5 zip 7z tar gzip 格式兼容",
            ),
            Tool(
                "benchmark",
                "speed",
                "性能测试",
                "引擎基准测试 测量 lzma 压缩和解压性能 线程 benchmark",
            ),
        ],
    ),
];

pub(super) const VOLUMES: Tool = Tool(
    "volume-create",
    "archive",
    "创建分卷压缩包",
    "分卷 分卷压缩 创建分卷 拆卷 多卷 分包 multipart volume",
);

pub(super) fn normalize(text: &str) -> String {
    text.trim().to_lowercase().replace("sha-", "sha")
}

impl Tool {
    pub(super) fn matches(&self, query: &str) -> bool {
        if query.is_empty() {
            return true;
        }
        // The case-folded keyword list is static. No join or allocation per row.
        query
            .split_whitespace()
            .all(|term| self.0.contains(term) || self.2.contains(term) || self.3.contains(term))
    }
}
pub(super) fn volumes(query: &str) -> bool {
    !query.is_empty() && VOLUMES.matches(query)
}

#[cfg(test)]
mod tests {
    use super::{TOOLS, normalize, volumes};

    fn commands(raw: &str) -> Vec<&'static str> {
        let query = normalize(raw);
        TOOLS
            .iter()
            .flat_map(|(_, tools)| *tools)
            .filter(|tool| tool.matches(&query))
            .map(|tool| tool.0)
            .collect()
    }

    #[test]
    fn descriptions_remain_searchable_across_the_compact_catalog() {
        for (q, want) in [
            ("批量检查完整性或解压", "batch"),
            ("恢复可读文件  ZiPx", "repair"),
            ("恢复卷", "rar"),
            ("包内恢复记录　rEv", "rar"),
            ("哈希值", "hash"),
            ("SHA-256、mD5  等哈希值", "hash"),
            ("按清单核对目录中的文件并列出差异", "manifest"),
            ("添加和管理解压密码", "vault"),
            ("设置默认应用", "associations"),
            ("右键操作", "shell"),
            ("压缩格式", "capabilities"),
        ] {
            assert_eq!(commands(q), [want], "{q}");
            assert!(!volumes(&normalize(q)), "{q}");
        }
    }

    #[test]
    fn shared_and_unmatched_terms_do_not_mix_commands() {
        for q in ["sha-256", "SHA256", "校验"] {
            assert_eq!(commands(q), ["hash", "manifest"], "{q}");
        }
        assert_eq!(commands("RAR"), ["rar", "capabilities"]);
        assert_eq!(commands("RAR   恢复"), ["rar"]);
        for q in ["恢复卷  哈希值", "校验文件大小", "右键操作 压缩格式"] {
            assert!(commands(q).is_empty(), "{q}");
        }
    }

    #[test]
    fn aliases_find_real_commands_and_multipart_has_a_dedicated_route() {
        for (q, want) in [
            ("  SHA-256    清单 ", "manifest"),
            ("SHA-256 HASH", "hash"),
            ("RAR5 兼容", "capabilities"),
            ("rar 缺卷", "rar"),
            ("zipX 修复", "repair"),
            ("压缩 预设", "profiles"),
            ("关联设置", "associations"),
            ("上下文 菜单", "shell"),
            ("深度 解压", "deep-batch"),
            ("LZMA 线程", "benchmark"),
            ("001", "join"),
        ] {
            assert_eq!(commands(q).first(), Some(&want), "{q}");
        }
        assert!(!volumes(&normalize("   ")));
        for q in ["分卷压缩", "创建 分卷", "multiPART", "Volume", "拆卷"] {
            assert!(volumes(&normalize(q)));
        }
    }
}

# Windows x64 原生依赖与许可核对

桌面程序使用仓库根目录的 Cargo 工作区。按 `Cargo.lock` 和 `qzip-rs/Cargo.lock` 分别检查 `x86_64-pc-windows-msvc` 的普通依赖与构建依赖。排除仅供开发的边及本项目的四个包。`cargo tree` 用于确定版本范围，不能代替对二进制中实际链接代码的审阅。

两棵图合并后有 504 个第三方包名和版本组合。503 个 crates.io 压缩包均在本机 Cargo 缓存中找到，SHA-256 与锁文件相符。另有本地 `unarc-rs 0.8.0` 和 `lzma-rust2 0.23.0`。后者同时存在同版本的 crates.io 原件和本地修改版，两者分别保留来源。修改版额外附带许可、修改说明和来源记录，源码进入单独的引擎源码 ZIP。

## GPUI Windows 设备与拖放补丁

原生发行包从 [GPUI 0.2.2 原始压缩包](https://static.crates.io/crates/gpui/gpui-0.2.2.crate)构建独立工作副本，保留上游 Apache-2.0 许可。183 个原始文件中包含 `LICENSE-APACHE`，未发现单独的 `NOTICE`。ab6 仅改动 `src/platform/windows/directx_devices.rs`，复用通过特性检查的设备和即时上下文。后续构建另用一份补丁处理 Windows 文件拖入、数据释放和取消状态。三份文件均标明 qing-zip 修改，按 [Apache-2.0 第 4 条](https://www.apache.org/licenses/LICENSE-2.0)分别记录修改声明和原始来源。

| 输入或输出 | SHA-256 |
| --- | --- |
| `gpui-0.2.2.crate` | `979b45cfa6ec723b6f42330915a1b3769b930d02b2d505f9697f8ca602bee707` |
| `native/patches/gpui-0.2.2-d3d.patch` | `3703cc5e186732d2de14c76db6e922133b4374dda2070cd6a324f1964a4774b0` |
| 原始 `directx_devices.rs` | `59c05d392ff2c23e4733115a93be40db086a5c0ffb3565c585c56ab2712c3337` |
| 修改后 `directx_devices.rs` | `5049c66ab8363d8f0bc2478f87418276e8a299ade1c66baaa0afbd054cea7214` |
| `native/patches/gpui-0.2.2-drop.patch` | `b780e3160221e4929550b92983f266f0f9dcc396460f67f9c1b7336a955ca360` |
| 原始 `src/platform/windows/window.rs` | `e8d8ce5c589e72ed3d6b86d8008b8e1cc0d4c471c272fd8e6c6f38351a714493` |
| 修改后 `src/platform/windows/window.rs` | `7a37a513f71ccd4c6804a1573e437559e1d7e4352496569602d54f5c592d5d00` |
| 原始 `src/window.rs` | `40d58470971ccd658ead4d4f788219658fb68b9486aff73e143835c09237ab18` |
| 修改后 `src/window.rs` | `a5a00ce1a73887c5daac0b75d9d6ed744c656fcd56ddf2428ea734d27862b6ce` |
| `rust/gpui-0.2.2/LICENSE-APACHE` | `752daf2fb234ca4a1fa372c073fe127f44b7b90fd2529ae44273a64f9d53da7a` |

`licenses/THIRD-PARTY-NOTICES.txt` 主清单保留原始许可记录。打包时单独追加变更原因、受影响文件、补丁在 qing-zip 源码中的位置及 SHA-256。上游许可全文在包内 `licenses/rust-notices.zip` 中，原始文本和发布清单附注分别核验。GPUI 的补丁随 qing-zip 源码提供，不属于引擎源码 ZIP。

升级 GPUI 前需复查上游设备创建与恢复、外部文件拖入和取消路径、许可、依赖图与补丁必要性。不能将已校验过的补丁直接套到不同版本。当前工具链会在修改版 GPUI 的原有 `src/taffy.rs` 报告浮点字面量类型回退警告。脚本保留诊断，不改动该文件。重建步骤见[打包说明](packaging.md)。

## 核验与维护

在已准备锁定依赖缓存的 Windows 构建树中运行以下命令。脚本只读取本机缓存、已保存的来源记录及许可文件，默认不写入。

```powershell
python -X utf8 scripts/native_notices.py
```

- 主清单 `licenses/THIRD-PARTY-NOTICES.txt` 在旧版 349 条原有记录上增加 276 条。原 349 条记录逐条与 `e3aa609` 核对，正文未改。原生发行流程选择其中 504 条，原生包不带只供旧界面使用的依赖许可目录。
- `licenses/native-rust-crates.sha256` 记录 503 个原始压缩包摘要。`licenses/native-rust-files.sha256` 覆盖 945 份文件，包括已有声明与阅读副本。`licenses/rust/` 下的源材料保留原始行尾与空格。新加入的许可直接从已校验的 `.crate` 字节提取，补充来源另核验。
- `scripts/native-notice-sources.json` 针对 21 个缺少独立许可文件的新增包，逐项记录版本位置、来源 URL、SHA-256、取得方式与适用限制。GitHub 文件还会按原始字节校验 Git blob 身份。17 项从 `.cargo_vcs_info.json` 对应的确切上游提交补齐。其余四项保留包内的许可声明和分开标明的补充材料，见下表。
- 归档 `licenses/rust-notices.zip` 包含 UTF-8 阅读文本和 `index.json`。相同的原始字节共用一段文字，索引保留每个路径、字节偏移、长度与 SHA-256。打包时逐项还原并比对 944 份文件。第 945 份 `licenses/rav1e-0.7.1/PATENTS` 保留 Windows-1252 原始字节，另有可逆转换的 `rust/rav1e-0.7.1/PATENTS.utf8.txt` 便于阅读。
- 锁文件更新时先审查新增依赖、原始授权和补充材料，再执行 `python -X utf8 scripts/native_notices.py --write`。若本地材料与新取得的原文不同，脚本拒绝覆写。核对版本清单、文件摘要和来源变更后再提交。不能用重新计算摘要替代对许可变化的复核。

## 需要区分来源的四项

| 依赖 | 原始声明与补充材料 |
| --- | --- |
| `mac 0.1.1` | 归档内 `Cargo.toml` 和 `README.md` 声明 MIT/Apache-2.0。另附 [Debian 同版本版权文件](https://metadata.ftp-master.debian.org/changelogs/main/r/rust-mac/rust-mac_0.1.1-1_copyright)。未确认上游有独立许可文件。 |
| `seahash 4.1.0` | 原始 `Cargo.toml.orig` 声明 MIT。另附 [Debian 同版本版权文件](https://metadata.ftp-master.debian.org/changelogs/main/r/rust-seahash/rust-seahash_4.1.0-1_copyright)。未能从上游 GitLab 独立确认单独许可文件。 |
| `convert_case 0.4.0` | 原始声明为 MIT。[该版本提交](https://github.com/rutrum/convert-case/tree/300d9eef9e8c970e15f324afbc3df8b6a4ebbf71) 未带单独 LICENSE。另附 [同项目另一提交的 MIT 文件](https://github.com/rutrum/convert-case/blob/f72ca63c9d579fbab22e361c76e39d31d1e86a2e/LICENSE)，适用性需复核。 |
| `simd_helpers 0.1.0` | 原始声明为 MIT。另附 [上游后续说明及许可](https://github.com/lu-zero/simd_helpers/commit/1f2abcdd342c33f85d9ccddeabc3e957583caa61) 与该提交的第三方说明，维护者明确提及 0.1.0。 |

以上核对说明材料来源和字节一致性。下游打包说明、另一提交的文本与包内原文有不同的证明范围。公开发布前还需复核四项来源差异、修改版随附源码及其他再分发要求。

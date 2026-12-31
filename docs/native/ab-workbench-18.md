# 0.20.0 第十八轮与第十九轮前的兼容性检查

## 第十八轮已经中断

2026-12-30 UTC+8，Windows x64。第十八轮从干净提交 `0eec7aa45bc1121623210b574e07858c03004545` 构建。用户暂停目标时结束运行器，核对 `evidence/ab18-matrix01` 有 104 份通过的场景回执，余下 453 项未验。没有完整索引。第十九轮新程序、脚本和样本均独立重跑，不续填旧结果。

| 本机 dist/ab-workbench-18 | SHA-256 |
| --- | --- |
| build.json | `d0cdee15d351df9391ae46d5c1899462dddba237d0ecfa1faf5db03be1fb1bf5` |
| 便携目录的 qing-zip.exe | `6004bd18aac86ce4cf4969b6791d1e1d51fdca33b74e1085bae3afdf85af2762` |
| qing-zip-0.20.0-portable.zip | `86a8b56636a934e826257a728534414509d3da0e3329a048d7aa3dc9b2ce1a8e` |
| qing-zip-0.20.0-setup.exe | `44d403005208a2c96f8862cbacc2f37bfda1c45a26ed44da55fdfcbc7651fc46` |
| qing-zip-0.20.0-source.zip | `22d02db2e2079b7e82f8395af89f9d869af98d0d85b06db7d1217ed7ffc196ee` |
| qing-zip-0.20.0-engine-sources.zip | `9b574e5ffa74ca64b3fe20c5d857e81a6fc70b154df19ab2da68c73191a3e6e5` |

[升级演练](upgrade-rehearsal.md)使用受管文件及模拟登记，62 份旧文件到 67 份新文件，217 处内存故障模拟通过。源码 ZIP 的 2,767 个文件、753 个源码输入、43 个组包输入、12 个应用图标尺寸及五组文档图标已核对。独立记录 `evidence/desktop/ab18-release-01/cross-check.json` 摘要为 `32969e6b2667d75357d42a0b144d367c1dc65ad41c9839a018c730cb35008f49`。未执行真实安装程序。

## 新增检查及失败对照

以下均为独立样本。只在普通临时文件、专用配置、私有桌面中操作。脚本见 [第十九轮计划](release-matrix.md)。本机相对路径起于 `evidence/workbench`。

- **原第十八轮 Release**　`v20-prefs-76-old-workbench_legacy_creation` 的五项均失败。旧 ZIP 基础预设 0 级沿用了 Deflate 并降成 5 级，9 级沿用了 Store 并降成 0 级。旧预设的默认压缩包日期仍使用最新来源时间。共享配置的主窗口和快捷窗口无论谁先提交，先提交的另一项时间设置均丢失。
- **第十八轮补充属性测试**　`v20-properties-76a` 的窄窗口没有独立属性按钮。改走“压缩包更多操作”后，`v20-properties-76b-workbench_properties_sessions` 4 项通过，复核 12 张截图。三卷 7z 的 Split 和 7z 两层共 40,174 字节，固实块 1 个。普通 ZIP 多行注释触发部分属性提示。两层独立加密 7z 分别使用各自唯一的已知口令，内包复用、关闭后重新提示、取消及最近记录符合预期。取消工具时子进程仍在，随后已退出。未观察到第二个工具和原子进程同时运行。
- **双栏联动**　`v20-prefs-76a` 两窗测试因私有桌面模拟点击未带激活通知，在插入路径前中止。向自有窗口发送激活通知后，`v20-prefs-76b` 的取消同步审阅通过，直接切换检查仍失败。主窗口已勾选，非活动双栏未同步。修复后在未刷新、未操作双栏的情况下复查勾选状态。没有授权删除，也没有提交同步操作。
- **第十九轮前专项复查**　调试主程序 `a7b52db63dcbcd94f6a4ef258d7c9cb91b8271370a01d97d1e22cbfc50e728f1`，配合第十八轮包内的工作进程、命令行工具及依赖。`v20-time-77a-workbench_legacy_creation`、`v20-time-77a-workbench_shared_add`、`v20-time-77a-workbench_limits_draft` 共 12 项通过，24 次启动、2 个后续实例、50 张截图。成品 ZIP 中的存储方法编号 0、Deflate 编号 8，两个顺序均记住来源最新时间和不保存成员修改时间。旧版参数按导入后的结构注入，未读取真实旧版用户数据。深度限制检查覆盖五条路径及重启，保留不足整 MiB 的原始字节量。
- 原生库和应用单元测试 195 + 220 项、应用严格 Clippy 通过。见 `evidence/v20-time-77-*.log`。本轮未测试系统剪贴板、真实 Explorer、特殊文件系统、真实低磁盘、系统重启或全局输入。

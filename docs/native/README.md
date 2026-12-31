# qing-zip 原生桌面重构

本目录随 `rewrite/gpui-native` 的模块提交更新。恢复工作时先读本页、功能对照和最近的本地提交，再用实际文件和运行结果复核进度。所有构建和运行记录区分开发版与交付版。

## 起点和边界

原生版以 v0.18.0 的 `e3aa609c779e430669dd184e6134704f172bc8ba` 为对照。旧版 WebView 界面及其专用测试保留在 `v0.18.0` 和 `backup/pre-v0.20.0`。用 `git show v0.18.0:obz-gui/src/app.rs` 查看旧实现，或在独立目录检出该标签复跑旧工具。

对照是原仓库 dist/0.18.0-x64 的正式便携版，SHA-256 为 `e6d55f047ec85f04ecad13f70096c6efdca5aeabc6af104212f83519cbae6d2a`。对照、运行日志、截图和本地测试数据在工作树的 evidence 下单独保存。保留现有安装、原始配置、系统关联、主线和远程。不得在本机测试备用数据流写入、事务或特殊文件系统边界。对这些路径只允许代码审查，实测留给获准的可丢弃隔离环境。

## 验收与进度

- 先从[当前交付与复测结果](v0.20-results.md)选择对应批次。第 25 轮的[原始包和完整清单](ab-workbench-25.md)、[互读与源码检查](ab25-compatibility.md)和[剩余验收](ab25-remaining.md)分别列出。对照旧结果时请使用对应提交及原有校准图。

- 已核实基线与工作树。基线源文件覆盖 Rust 命令注册、前端模块、引擎请求、安装和系统集成脚本以及 GUI 回归脚本。详细功能逐行在 [迁移清单](parity.md) 核销，浏览模型另见 [浏览说明](browser.md)。
- 0.19.0-dev.1 为前九轮本地对照使用的开发版本。应用、列表模型、桌面服务和命令行从 85738dc 起统一为 **0.20.0**。见[换版说明](v0.20.md)和[本地交付复核](v0.20-results.md)。版本号本身不表示安装、签名、推送或公开发布已完成。
- 核心工作台需要实测打开、选择、检索、排序、压缩、完整性测试、解压、冲突、取消、任务并发、原包保护。图片和文本预览、嵌套归档、编辑回写、批量恢复、设置及系统入口单独验收。
- 对照见 [基线实测](baseline.md)。运行时必须说明显示器、缩放、构建、样本、操作、进程树、重复次数和分位数的定义。每个窗口需要检查可视结果、输入、关闭及错误路径。首轮新进程不能当成冷缓存。模型微基准不能证明 UI 响应时间。
- 完成全部迁移、安全与兼容性回归、实际安装包和便携版验证、许可清点前，保持开发状态。禁止从编译成功推导功能已可发布。
- 保留正常的用户提供密码、用户主动选择的密码本条目及归档数据恢复。旧版口令猜测不进入原生应用，须在差异清单标明。

[各轮交付与实测](v0.20-results.md)汇总当前可核对的构建及限制。按主题查看[输入与校验值](fields.md)、[十万项输入观察](large-input.md)、[升级演练](upgrade-rehearsal.md)以及[实窗回归与离线索引](release-matrix.md)。另见[第十一轮同机对照](ab11-classic-performance.md)和[启动归因](ab9-launch-review.md)。每一份回执只对应报告列出的构建。

## 模块和责任

| 模块 | 责任 |
| --- | --- |
| qzip-rs | 已有的归档引擎、文件系统保护、操作请求、格式和工作进程 |
| qzip-gui / qing-desktop | 独立于 GUI 的桌面服务，调度、进度、取消、回收确认、批次、嵌套、外部编辑、预览、系统入口 |
| native-model / qing-model | 归档和本地列表索引、搜索排序、选择、树、双位置文件操作 |
| native / qing-zip | GPUI 主程序、控件、导航、表单、业务策略、设置迁移、无障碍与多窗口 |
| scripts/native-bench | 受控的原版与原生版运行时采样 |
| docs/native | 验收清单、技术决策、复现办法与阶段记录 |

## 恢复工作

使用 x64 MSVC Rust 工具链。先进入独立工作树，执行 `git status --short --branch`、`git log -8 --oneline`，确认改动归属。用 `. .\scripts\native-env.ps1` 在当前进程中查找 Windows SDK 的 fxc 和资源编译器。应用使用 `cargo build --locked --manifest-path native/Cargo.toml`，库各自保留锁文件。运行界面前必须建立独立数据目录，隔离 APPDATA、LOCALAPPDATA、TEMP、TMP，并设置 QING_ZIP_ISOLATED=1。不要对工作主机执行整套未经筛选的引擎或集成测试。

[进度及复测入口](worklog.md) 记录阶段提交和回执。[首轮实测](ab-workbench-3.md)、[同机十轮 A/B](ab-workbench-4.md)、[恢复和工具](recovery-tools.md)、[第六轮实窗](ab-workbench-6.md)、[交互与录像](ab6-interaction.md) 和 [帧测量说明](frame-measurement.md) 区分用户操作、进程数据和实际呈现。[技术决策](decisions.md) 记录选择理由与约束。[构建说明](packaging.md) 和 [许可核对](notices.md) 给出交付前检查步骤。

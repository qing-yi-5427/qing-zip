# 0.20.0 第十七轮实窗和换版复核

2026-12-30 18:35:58 至 18:37:23 UTC+8，在 Windows x64 从干净提交 `1deec779840465c63ae3f83a5ca0f6cc826549e6` 离线构建。源码分支 `rewrite/gpui-native`。下列文件和展开的便携目录均在本机 `dist/ab-workbench-17`。版本资源核至文件版本与产品版本。此组未签名，未发布。

| 文件 | 字节 | SHA-256 |
| --- | ---: | --- |
| qing-zip-0.20.0-portable.zip | 29,032,884 | `ac7c21194e11ab21a2ebc43c3888ecd719992752e0c52195653ffd0de1e91047` |
| qing-zip-0.20.0-setup.exe | 18,272,689 | `d9b3d79b25f33306bce03afeefa9936bea883e89d32947f8f5b89d332d71fba9` |
| qing-zip-0.20.0-engine-sources.zip | 20,667,204 | `9b574e5ffa74ca64b3fe20c5d857e81a6fc70b154df19ab2da68c73191a3e6e5` |
| qing-zip-0.20.0-source.zip | 30,316,032 | `cf02b4aa9048c9c3e191d2ea5312d211dd7f8f4f59130b442bbd06aea0124d74` |

构建清单 SHA-256 为 `3f63b8573d13d5084ee2f4143e5ac4e1ca578831a33a0f2e8c3517a6f6aec891`。主程序为 `0d53a9e827a15617ca832d30a0e60f7492c27ead02956042a9f94547097bee55`，编译回执为 `0fdd35d3ed78b876e0bc1a5023a6ecd347d5284614282a0c1fdecbff33ca6951`。检查 749 个源码输入、43 个组包输入、66 个便携文件和 106 个引擎来源文件。主程序、安装和卸载资源中从 16 到 256 像素共 12 个尺寸相符。另核对独立项目源码压缩包内 2,760 份文件共 64,620,405 字节、对应 Git 对象和 ZIP 注释。打包、依赖及来源相关测试共 43 项通过。

## 实窗回归

18:37:28 至 19:05:39 UTC+8，在隔离桌面和专用进程组中逐一检查配置、界面和适用的文件结果。窗口报告 144 DPI、160 Hz。共有 6 组检测到合成等待放慢并启用延时，最长间隔下限为 358 ms。此处只验功能，未据此估算物理帧时间。复跑时采用上述提交中的[测试计划和同版本驱动](release-matrix.md)。

| 核对项 | 结果或 SHA-256 |
| --- | --- |
| 首次完整运行 | 140 组，546/550，未使用复跑 |
| 整组通过并核查截图 | 136 组、537 项，下列启动与截图统计仅含这些组 |
| 启动 | 651 次主程序、9 次后续实例、1 次旧版 |
| 索引 | 2,529 处链接，2,128 个不同目标，1,984 张不同截图 |
| LF 归一化计划 | `29f1e9f4105083dfacea32142c88085ae13057b70136a6f2b460c5850d1b6d57` |
| `evidence/ab17-matrix01/summary.json` | `fff6edefd9b77c6232cd51b5cb98ba7c4e347719729d0ef4db0b1a188e65dc00` |
| `evidence/ab17-index01/ledger.json` | `cc5e6eb684bb2dfe6e8b93f43f369c653c66b6dc663aa47bfff3344a24636ba0` |
| `evidence/ab17-index01/index.md` | `a81a2badff21f6dff6c2d66e55a9cd93837da5d6f734d9b0de47cf409cdedd3d` |

**本轮保留失败，不作为交付包。**

- workbench_verification_cancel 的 cancel_selected
- workbench_selection_burst 的 toolbar
- workbench_parallel 的 retained
- workbench_repack 的 background

### 失败保留及复查方式

- 两次从任务页取消正在写出的解压，原包仍在。选区解压和智能解压先前已写出部分文件，窗口未自动列出“检查输出目录”。失败发生在核对保留项之前，不能根据窗口状态推定文件内容正确。提交 `0fb6bd3` 记录用户在任务页主动取消的任务及所在位置，其他操作和后续切换仍有优先权。
- 连续勾选和点击选区菜单，菜单正确识别两个条目。关闭时焦点回到按钮，未能接续刚操作的行。`d50098d` 将鼠标入口与键盘入口的焦点归还对象分开。
- 解包后重打包的后台用例在等待历史显示完成时超时。截图中解包任务在清理临时文件，已运行 14 秒。同期存在编译工作，不能断定是它引起。在未观测到编译器时，使用相同二进制和相同脚本独立重跑这一组，背景操作和中止均通过，校对解出目录、生成的 ZIP、原输入和前台分割任务。独立证据为 `evidence/workbench/ab17-repack-01/workbench.json`，SHA-256 为 `7a06791753934cfce848312a9a5cd881e9cadbd28c805e42739d776ef9d8afd7`。该次进程寿命为 17.13 秒。截图文件修改时间显示，前台分割完成图与任务历史完成图相距约 10.08 秒，包含操作、轮询和截图开销。不能把这段时间全算成清理耗时。这次独立复跑不更改第一次结果。

## 普通范围验收

M05 使用 `evidence/ab17-matrix01` 中各组下的 `workbench.json`、单个案例的结果和原图。索引已按哈希和像素复核。使用单独测试目录、真实引擎和自行构造的损坏样本。

- `workbench_recovery` 的四例覆盖修复后打开、重试、选择性取回与拒绝损坏项。一份 ZIP 保留一个通过复核的条目，另一个舍弃。重试仍保留首次输出和回执。普通解压被拒绝后只取回 `safe.txt`，对损坏的 `other.txt` 未写出文件。原包和既有目录均保留。
- `workbench_maintenance_more/mixed_zipx` 回读 `first.txt` 和 `last.txt`、跳过方法编号 12，复核原件。这些样本不能证明所有 ZIPX 方法都可恢复。
- `workbench_repair_offer` 对文件占用先给重试，释放后通过检查。CRC 不符才给出修复入口。`workbench_repair_encoding` 的三个案例核对 CP950 的“01-測試.txt”、切换来源和同路径替换后的处理。
- `workbench_repair_cancel` 在逐项检查 256 MiB 样本时发起取消，保留原件。范围仅限普通临时文件，不包括故障注入和特殊文件系统。
- 另查 `workbench_comment_encoding` 的 UTF-8 自动、指定 GBK 的 UTF-8、指定 GBK 的 GBK 和边界草稿。四份单案的 `preserved_encoding` 均为真。之前 AB16 两例虽符合旧脚本的断言，实际没保留 UTF-8，故不使用旧结果支持本结论。

## 升级媒介

将旧版 0.18.0 与本轮 x64 安装包作为数据读取。按照 [S07 普通文件演练](upgrade-rehearsal.md)复核受管内容和回退。模拟测试程序为 `184ca46aa90db6df2008d37e4496ea953b876edec5b088f4348c82d0a1160d09`，单次执行 `tests::simulation::release_plan::pinned_release`，36.39 秒通过。原有 62 份受管文件中，35 份原样保留，23 份替换，4 份退役。新增 9 份，升级后逐一核对 67 份。无归属的旧目录拒绝覆盖，另保留三份非受管样本。测试模拟登记失败、升级、修复、移除与重装。在内存中核对 61 个升级断点及安装和移除各 78 个断点，共 217 个。没有对磁盘注入故障。

回执在本机 `evidence/desktop/ab17-release-01`。未启动安装器，未更改实际安装、快捷方式、Explorer 或系统登记。真实升级、权限及文件占用仍缺隔离环境验证。

| 文件 | SHA-256 |
| --- | --- |
| review.md | `423a31a2515407923005ed5e80805daf9306f61b3ba79043d2c9e7b6118b9bc7` |
| cross-check.json | `e2301f053b09d55e1db8c3ef212b3dba747e36e4b8b199718f74f25b1120fc3c` |
| hosted-plan/receipt.json | `7475d8d0b90073b749fe05472e5f66d33f54c75b11ec7515aa74f9191148eb25` |
| upgrade/receipt.json | `e9a53e19b5130e20b0e253314322ac4257c515f9b12cc478058dcf3f22c2f112` |

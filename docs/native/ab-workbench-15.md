# 0.20.0 第十五轮与普通文件升级复核

2026-12-30 16:52:33 至 16:54:29 UTC+8，在 Windows x64 的 `rewrite/gpui-native` 从干净提交 `0f195676163afd33ab392bda8d749d3f61c6c3f7` 离线构建。完整源码、便携目录与下表压缩包在 `dist/ab-workbench-15`。应用资源版本、文件版本均为 0.20.0。

| 文件 | 字节 | SHA-256 |
| --- | ---: | --- |
| qing-zip-0.20.0-portable.zip | 29148933 | `8db164921bb82e1259b08ce1eeb43179777083d067745a6eee3e8c8ff894a9ce` |
| qing-zip-0.20.0-setup.exe | 18445621 | `af9c4e63aa6a73db2ea6133e6298e1cf6a61d3a68910491c376485fcf3b516f0` |
| qing-zip-0.20.0-engine-sources.zip | 20667204 | `9b574e5ffa74ca64b3fe20c5d857e81a6fc70b154df19ab2da68c73191a3e6e5` |
| qing-zip-0.20.0-source.zip | 30216353 | `eeaa2e93d71a58fd5f5d0c616bb66dbde34cbc7a257d506fac210275404ab835` |

`build.json` 的 SHA-256 为 `cf95e48bf68cd8c2c8182c2eb3845269e6e58b8ec50d63c40129efb6e7f40552`。主程序为 `7aeca258906a6603a0e302865b3db9f715b60402dc7ed92a8120b1f4da4dab71`。本地编译回执为 `bd83bae3dcce353d7a4d6b82b53c2fade6e21b2098ee97540ee80e8731637f24`。检查 745 个源码输入、41 个组包输入、66 个便携文件和 106 个引擎来源文件。应用、安装器和卸载器图标资源从 16 至 256 像素共 12 档相符。项目源码 2,727 份共 64,389,320 字节，按 Git 对象、长度和 ZIP 注释逐项核对。40 项打包与来源测试通过。保留了 504 个依赖版本、503 个包校验值、945 份声明文件及 21 项补充记录。

## 实窗回归

16:54:34 至 17:20:30 UTC+8，144 DPI、显示模式 160 Hz，独立桌面与进程组。测试使用临时输入和临时配置。每项对照实际 UI 状态和适用的目标文件。界面检查受系统合成节流影响，未将这组测试间隔作为物理帧时间。工具见[复跑说明](release-matrix.md)。运行环境及排除项与[第十四轮](ab-workbench-14.md)相同。

| 核对项 | 结果或 SHA-256 |
| --- | --- |
| 首次完整运行 | 124 组、500/500，未复跑 |
| 启动 | 605 次主程序、10 次后续实例、1 次旧版 |
| 索引 | 2,377 处链接，2,001 个不同目标，1,873 张不同截图 |
| LF 归一化计划 | `3604e08379dce366d94eb621f50f4cb8b8eef2229747659b34b102323c360a5b` |
| `evidence/ab15-matrix01/summary.json` | `eafa06c833a2e706a0abab33c6e0d678ac6ae81977b3c503f6157a28b67c0a94` |
| `evidence/ab15-index01/ledger.json` | `284ef0d281ff07ac8707e1eac2cab2683501d0fb9b781f9550b009dd452ae816` |
| `evidence/ab15-index01/index.md` | `9b21d6ca2e9582ddb659057acdc50f03e0c74a6f0658da5bd4015c133431a028` |


## 升级媒介

使用 [S07 普通文件演练](packaging.md)的固定输入。核对 10 份 Rust 输入和 11 个部署输入后复用测试程序 `184ca46aa90db6df2008d37e4496ea953b876edec5b088f4348c82d0a1160d09`。仅运行 `tests::simulation::release_plan::pinned_release`，36.99 秒通过。把两个安装包当数据读出，包括卸载程序。原来的 62 个受管文件中，35 份保留，23 份替换，4 份退役。加入 9 份后逐一核对 67 份。无归属的旧目录会拒绝覆盖，登记失败回退旧版，正常升级、暂移主程序后的修复、移除失败回退、成功移除与重装均符合预期。3 个非受管样本保留。内存状态注入 61 个升级断点以及安装和移除各 78 个断点，217 个均核对文件表和模拟登记。未在磁盘上注入故障。

`evidence/desktop/ab15-release-01` 下的核对记录如下。未执行安装程序，未写入实际安装位置、Explorer、快捷方式和注册表。没有将模拟登记等同于实机升级。

| 文件 | SHA-256 |
| --- | --- |
| review.md | `d8ab0caae2f4b346ce42ddeb3f4588bf409545d675a94c2cdc37684b86d8714f` |
| cross-check.json | `370cef04f6673b0ded24ba2f3b2fdc8591e8985a831b6ca4872e256ba6dc5455` |
| upgrade/receipt.json | `84741d5621407a0b75cac6cef2465757cbc1932396ac7aca5dd5788117e65452` |

## 普通范围验收

通过 [第十五轮计划](../../scripts/native-bench/ordinary_cases.toml) 中 `0f19567` 版本的驱动及下文注明的独立复测核对。本地 `evidence/ab15-matrix01` 的组名以 `workbench_` 开头。每组保留用例 JSON、动作和图像。重审依据另见 `ab15-create-review/README.md` 与 `ab15-extract-review/README.md`，这些审查记录保留了当时未运行的项目。补证结果另列，不计入 500 项。

- **C03**　`formats` 36 项覆盖 20 种输出、14 个附加组合和 8 种单流格式对目录和多文件的拒绝。用 7-Zip、NanaZip 读取适用的输出，部分由 zipfile 或 tarfile 交叉核对。SFX 仅按数据读取。`format_controls` 13 项验证方法、参数、受限控件与实际输出。只覆盖所用读者及版本。
- **C06**　`encrypted` 12 项用单个已知测试密码核对 ZIP 的 AES 256/192/128 与 ZipCrypto，ZIPX 三档 AES，以及 7z、SFX 各两种文件名策略和确认错误。另查 `edit_menu/protected`、`format_controls/empty_password` 和不支持密码的格式切换。仅核对本程序传输路径、测试配置、预设、受保护控件与回执，没有对操作系统全局日志或全部子进程逐一采集。不尝试猜测任何密码。
- **J04**　`parallel/close_busy`、`sessions`、`writeback_scope` 覆盖继续、停止、丢弃、逐层确认、外部编辑和退出期间迟到请求。`busy_exit` 核对已完成的 3,800 个文件，重启时仅续余下两个输入。深度取消后续跑另核 6,100 项。`deep_exit` 复核主窗口、快捷窗口、继续和退出后重开。`verification_tabs` 核对 8,701 项、无关标签关闭和源标签关闭时的占用。正常退出不代表断电恢复。
- **E03**　`many_results` 的 13 个同名项、窄窗和分页，`conflict_copy` 的跳过、改名，`intake` 的来源和目标过期，`interrupted_edit` 的目标变更，以及 `batch/conflict` 的取消、实际确认替换与迟到目标拒绝。补测见下文的 `blocked_parent` 和 `blocked_directory`。旧偏好保守回退、变更后重新审阅由原生配置和授权测试补证。实际替换用批量入口验证，两个阻挡样本只预览，未授权替换。
- **E04**　`scope`、`extract_quick/numbered`、`recovery` 核对空选区、同名项编号保存、未选块损坏阻断和显式救援。`verification_tabs` 与补测 `cancel_selected` 分别观察成功、关闭和取消后的读句柄。另对引擎普通 ZIP、7z 与分卷做 9 项定向测试，实测复用、取消、内容损坏、身份或参数变化、末卷变化、发布前撤销及回退，未由读句柄状态推断复用。`evidence/v20-lease-64/results.log` 的 SHA-256 为 `40e3bf9c3aef5c4bcf31e23b33610b07db05af9eb56e00dd9e66259c5b560701`。
- **E05**　`retry`、`interrupted_edit`、`encoding_extract`、`parallel/retained` 核对换目标、同大小同时间换件、占用解除后只补跳过项、七种手选编码和部分发布后的禁止直接重试。另见下文 Big5 和补卷实测。未确定的留存数量按保守状态分支检查，未外推其他分卷格式。

## 后续复核

在完整计划结束后，单独用相同 Release 跑 25 项草案。初次 `ab15-extra01` 中 19 项通过。两个目录次序问题复现。另四处超时分别涉及一个任务时的按钮名称、自动改名未先要求预览、创建任务名称和从任务历史返回标签。依据源码和实窗状态修订动作，`ab15-extra02` 三项通过，另一项发现任务面板按 Esc 未关闭。保留两次原始结果，不把它们并入完整计划。

- `extract_checks` 对 `book.v2.tar.gz` 单文件、同名顶层、混合根切换选区及普通/智能方式，核对预计位置、真实目录层级、大小写和文件字节。文件阻挡父目录、目标为已有目录时，检查大小、时间、路径，停止与仅预览替换都不改动已有文件。E01 的主按钮按范围显示，快捷深度路径保留原件。不同于旧版自动回收偏好，实际回收另验。E02 真实位置与系统对话框仍缺证据。
- `retry_decoding` 切至非默认 Big5，选择第二项，先查看同名文件。目标内容变动后必须拒绝旧确认，重新显示大小并保留原件。再次批准后只输出选中成员的改名副本。`volume_resupply` 在只含第一和第三卷的普通目录补齐三卷 7z，确认前无输出。检查选定目标与全部 2,210,169 字节。
- `verification_cancel` 先提取单项，再提取目录，发布中取消。关闭窗口或换页前确认读取已释放，再检查留存内容和先前结果。`created_select` 从两份新包中打开第二份。`output_inside` 拒绝 ZIP 来源内输出并纠正。`time_storage` 把 ZIP、7z、SFX 的默认、全存、仅修改、不保存四种策略与参考读者对照。没有模拟文件系统保护失败或执行自解压文件。

### 修正后

[目录树实测](tree-order.md)记录名称次序和复用开销。修正最近任务面板时，第一次只把焦点交给工作台，仍未恢复原先编辑位置。第二次保留鼠标按下前的焦点和被遮挡控件的身份。输入不再落入隐藏搜索框。用鼠标或键盘打开均测试 Esc 和返回位置。嵌套写回和留存记录保留完整可访问路径并优先显示末段。缩短重复的提示。配置读取失败时在设置页显示可执行的中文提示，保护原文件。

| 本机独立复测 | 结果 |
| --- | --- |
| `v20-focus-62` | 13/13，14 次主程序、1 次后续实例、44 张截图，含并发、取消、键盘操作。 |
| `v20-final-63` | 32/32，36 次启动、91 张截图。包含上述 25 项及写回、设置、损坏配置。 |
| `v20-final-63-workbench_extract_checks/task_focus` | 另一个标签搜索时解压 10,000 项，完成后追加字符，查看任务、返回、退格，Tab 和 Enter 重开并还原按钮，进入历史及详情，逐个核对落盘字节。 |
| `v20-final-63-workbench_verification_cancel/cancel_selected` | 13,400 项中取消，观察到 19 项后发出请求，最后保留 23 项。与上一项一同复核 24 个文件。 |
| `v20-focus-63` | 原生单元测试 186 + 208，严格 Clippy 通过。补丁版 GPUI 调试构建及应用 Clippy 通过。 |

第二组程序 SHA-256 为 `6968ee374b8457b091965155433610e04fd3353aa3ae8a64b631e31e3bdb5149`。两组图像回执分别为 `evidence/v20-focus-62-aud.log` 和 `evidence/v20-final-63-aud.log`。调试构建结果和 AB15 分开，后续版本的 525 项计划见[复跑说明](release-matrix.md)。受保护文件系统边界、真实回收、系统默认应用、物理输入法与混合屏幕交互均未因本轮补测而核销。

# 0.20.0 第二十一轮实窗与升级复核

在 Windows x64 从 `1e1a3d82adae13d8552667f143f0cd9da61a065c` 干净构建。构建开始于 2026-12-30 23:03:26，结束于 2026-12-30 23:05:52（UTC+8）。本机目录 `dist/ab-workbench-21` 中的文件均有同名 .sha256。未签名、未发布。

| 文件 | 字节 | SHA-256 |
| --- | ---: | --- |
| qing-zip-0.20.0-portable.zip | 29,205,552 | `b4018942e893136a33da90dc1d73aa85f28df0d5e052fc1bfb36820cdf32ad2b` |
| qing-zip-0.20.0-setup.exe | 18,431,509 | `653b3e91cda1d66c3518af954a560f5e78e48281439c051b4e39d956fa739bbf` |
| qing-zip-0.20.0-engine-sources.zip | 20,667,204 | `9b574e5ffa74ca64b3fe20c5d857e81a6fc70b154df19ab2da68c73191a3e6e5` |
| qing-zip-0.20.0-source.zip | 30,437,623 | `cfdda2195a6afea3e31c6ee23443f1c1dc8cee9ee17b490163a1afabb67aba51` |

构建清单 SHA-256 为 `70b423730887f03d04c9db6c4208dfd63df0fb028b084706406424566245d9b7`。主程序为 `1d9e1ce78d23d78139973bb5362b07fc04868f337f24496c30325aaf18957384`，编译回执为 `ac4fe60b6f7183424ac5d9bd1845a1acde9165834cc146cde3c6d8ee575fd222`。核对 755 个编译来源、43 个组包输入、66 个便携文件及 106 份引擎来源。项目源码 ZIP 含 2,794 份文件共 64,914,171 字节，与 Git 对象及提交号一致。独立交叉复核包括 183 个 GPUI 源树文件、4 份平台补丁、944 份 Rust 授权和声明及 14 份其他声明。主程序、安装和卸载图标均核至 16–256 像素共 12 档，另有 ZIP、7z、RAR、TAR 和通用归档图标共 60 幅。

## 实窗回归

2026-12-30 23:05:58 至 2026-12-30 23:37:28（UTC+8）。使用[本提交的独立配置、场景及原始回执检查](release-matrix.md)。首轮失败保留在索引里。以下启动与截图只计算已整组通过并复核的回执。 窗口报告 144 DPI、160 Hz。功能脚本中有 0 组根据合成等待时间放慢输入节奏，最大间隔下限 0 ms。这里不据此推算帧时间。

| 核对项 | 结果 |
| --- | --- |
| 首轮 | 158 组，601/602 |
| 整组核验 | 597 项，725 次主程序启动，12 次辅助启动，1 次旧版启动 |
| 本机离线索引 | 2,826 处文件链接，2,386 个不同目标，2,224 张不同截图 |
| LF 归一化清单 | `78b8290df231f0f503876d3f1031c724e49755b9bd5f2b5da2f473d71d0dd136` |
| `evidence/ab21-matrix01/summary.json` | `6f7ac38616d6c656226c3cebf358f47b3954d57d783adba563038092be2eadd7` |
| `evidence/ab21-matrix01/plan.json` | `aba11c20c07c958ad6a7777475a4cce11581e749e131ceaf5b2df7fec1b6a37d` |
| `evidence/ab21-first-only/index.md` | `9593061179db443d5046ecc38c2dde66b826d1aae37e73f460b64632b634cd22` |
| `evidence/ab21-first-only/ledger.json` | `8e7a94961841fdcaeeefff8a8f4bf87ff66af79efeab02f25b0e4f182b7a9d8e` |

## 同步后进入目录

`workbench_sync_review/change_mode` 首次失败。同步前在两种更新方式间切换，确认过期的删除清单已经消失，重新审阅后提交。提交后，脚本已核对 ZIP 的完整成员集、CRC 和每项实际字节，列表中也有 `keep.txt` 与 `marker-A.txt`。点击 `docs/` 后向本次窗口投递一次回车，预期进入目录并见到 `docs/local.txt` 和 `docs/new.txt`，实际显示“所选项目属性”，其中为两个文件、24 B。

首轮 `case.json` 记录了退出后来源完整和目标 SHA-256 `b81464c6f63ac987eae9074d5b0d8ed447e4f842d8013542d3d4a80632b25e66`。等待进入目录时抛出异常，跳过了原脚本末尾的退出后第二次内容逐项检查。保留原始 `failure.png` 和退出回执。索引使用 `--first-only`，没有拼接重跑成绩。

`native/src/app/commands/shortcuts.rs` 中普通回车进入目录，Alt+Enter 打开属性，`native/src/app/popup.rs` 中的显式属性菜单也会打开该窗口。回执只记录脚本投递的操作，不能断定分派时应用看到的修饰键或发生原因。未读取系统键盘状态，未修改快捷键。

1. 用原脚本、原包和原顺序复测整组，5 项通过。
2. 补充脚本保留快速路径，另外在同样的换模式操作后等到“已选 1 项，2 个文件  ·  24 B”，确认没有弹出菜单或属性，再投递一次回车。整组 6 项通过。发布后先记录已验证内容，退出时即使导航失败也检查同一版本和全部成员。
3. 单独在 `docs/`、`notes/` 和 `docs-old/` 间轮换，点选、发送一次回车、检查恰好两子项、退回、检查根目录。24 次均成功。12 次不插入等待，其余请求 6、16、32 或 90 ms 间隔。测试记录的是消息投递时间，不能换算成视觉响应或物理键盘延迟。

## 普通范围验收

下列简称与 `evidence/ab21-matrix01` 下的组名对应。除 `preview*`、`browser*` 等独立脚本，省略 `workbench_`。使用[构建前检查](before-ab21.md)中的独立工作目录和自制输入。涉及系统入口、真实回收、外部接收方和特殊文件系统的验证边界仍见[迁移清单](parity.md)。

| 编号 | 样本、操作和结果 |
| --- | --- |
| B08 | `encodings`、`encoding_review`、`encoding_extract`、`encoding_edit` 和 `encoding_keys` 覆盖 UTF-8、GBK、Big5、韩文、日文、CP437、CP866，检查候选与错误示例、换源失效、打开与预览、校验、选解及修改后读回。单文件与四个文件轮换各做 12 次点选接空格，逐项核对正文和焦点。保留[上轮日文预览首次失败](ab-workbench-20.md#预览首次失败)，本版对应组首轮全部通过。 |
| B09 | `properties`、`row_info`、`properties_sessions`、`overlap_properties` 覆盖大小、加密、时间和目录去重，核对整包实际信息及切源、取消。另在两份 GZIP 的整包、单项和选中栏核实“未知”。逐一读回 GZIP，其中一份确实为空，另一份包含文本。列举时均无可确认的解码长度，不能因为字段缺失就显示 0 B。 |
| E01 | `extract_quick`、`extract_preferences`、`deep_scope`、`projection`、`recycle/automatic` 和 `extract_checks` 检查智能、直接、编号、深度、只有筛选、提交范围及保留方式。三份 `book.v2.tar.gz` 为单文件、同名顶层和混合内容，目标为 book.v2、Book.v2、book.v2，分别写入 1、2、2 个文件。补测同一表单从已选切到整包再切到当前目录，只有该目录中的内容落盘。实际回收另列 E06。 |
| M03 | `changes`、`parent_refresh`、`maintenance_more`、`comment_encoding` 和 `encoding_edit` 核对目录与大选区、删除分页、改名及注释，含原编码、边界长度和不能改写的旧条目。`readonly_edit` 中普通编号和分卷 7z 的 F2、Delete、Insert 都被拒绝。补测删除 `docs/` 确认框不含 `docs-old/`，确认前换成同长度、同修改时间而身份和内容不同的 ZIP。重按确认被拒绝，退出后新包版本、CRC 和所有成员保持不变。 |
| T01 | `tool_focus`、`tool_descriptions`、`filter_keys`、`tool_return`、`tool_submit` 覆盖别名、多词、SHA-、无结果、分卷、清空、返回和后台完成时保持焦点。用 `inner_repair`、`repair_encoding` 对照外包、内层来源与编码，核对关闭失效和换名重试。`properties_sessions/cancel_switch` 及 `repair_cancel/descriptor_256m` 复核原进程结束、没有半份修复结果及重试。未依据采样间隙推断取消中间帧。 |
| T05 | `tools` 核对读写能力、11 档字典、拒绝 257 线程和 21 轮、取消后无分数、单线程单轮双向结果及原始报告。`runtime_status` 从独立副本移走创建模板，SFX 可读且创建选项消失。另一个副本验证备用引擎的实际位置、摘要与格式差异。全机无引擎及策略禁用只有状态分支测试。LZMA 分数不代表文件吞吐量。 |
| P03 | `preview/limits` 核对文本 2 MiB 边界、图片 32 MiB 加一拒绝、立即关闭换项后无过期正文。另核对 `preview` 的来源、密码、网格，`preview_integrity` 的缓存淘汰、替换后还原与重新授权，`preview_restore` 和 `preview_tabs` 的清理与重开。192 MiB 解码、64/4 MiB 原始缓存及隔离测试见同源的 `evidence/desktop/ab11-creation-01/preview-cache.log`。96 项和 12 MiB 缩略图上限、过期策略与在途复核见 `evidence/v20-workflow-82-test.log`。策略令牌仅在测试中替换，未改机器策略。外部查看器另列 P02。 |

## 同一程序的补充回执

每行是 `evidence/workbench/<批次>-<脚本>/workbench.json`。下表包含完整复测和专项，合计 26 个通过结果、37 次主程序启动、3 次旧版启动、99 张 PNG。与首轮部分重合，不叠加到 602 项。核对程序摘要、实窗退出、图像集合、摘要和非空像素。脚本在发行程序构建后整理，见[专项复跑](supplementary-checks.md)。

| 批次 | 脚本 | 通过项 | 主程序启动 | PNG | SHA-256 |
| --- | --- | ---: | ---: | ---: | --- |
| v20-recheck-83 | `workbench_sync_review` | 5 | 5 | 18 | `f66d974220422bdf9fe7744807437a52cff343010e13f124ea25c7d697d0cf51` |
| v20-modes-84 | `workbench_sync_review` | 6 | 6 | 23 | `f40cc8488d47cb065e05033488e25241d9f68f6bbaf4fd6f9bb457dcd9a49196` |
| v20-sup-85 | `workbench_runtime_modules` | 1 | 2 | 4 | `bd5ad443ec95d03a84ff6e5b00d2c4c9e5925c6af076d8c5fc31c5d33e257634` |
| v20-sup-85 | `workbench_directory_review` | 2 | 2 | 5 | `50633485d3de14b4b6c8e83b709f235cab09c47b34d19d0d656e3c515329d8ce` |
| v20-sup-85 | `workbench_vault_consent` | 2 | 5 | 6 | `1b8b371fa4e2cc5bff41b0006ef05051618f4fdf1ba36919bfa6924e4fb42037` |
| v20-sup-85 | `workbench_rev_incomplete` | 1 | 2 | 5 | `7e17792914375b49a68f7efe2dc7e6af019f6a95731af1a00944936b68d76c99` |
| v20-sup-85 | `workbench_window_restore` | 1 | 1 | 6 | `06be3121a3518c2bb7eb1815d958dd718fef74083c984ed9ab3ddff0ffe3d6d6` |
| v20-extract-86 | `workbench_extract_recheck` | 2 | 2 | 9 | `dd836ffd81a340bad4a2ec664d73f805a129e45fd710b10aabb97ec814a44777` |
| v20-monitors-87 | `workbench_monitors` | 1 | 1 | 5 | `4aa723f91a96b4efe9279a91d70be6baeb21ddf7c5e01dde4e4b1532b311a72c` |
| v20-pref-88 | `workbench_legacy_fields` | 3 | 9 | 12 | `ba8540a41c2b82f627315a0dc745b50f5cf641f6e0109878f30c7961d67239cf` |
| v20-props-89 | `workbench_unknown_properties` | 2 | 2 | 6 | `2f926f2fd670e04caccf8a08945aea490337ee0677c36c2ed7e2afa7af1595c1` |

### 设置、密码与原件

- S03 先看 `upgrade/migration` 中真实旧版控件的选择，再看表中 `legacy_fields`。用临时旧 WebView 建立明确、缺省和异常值三份合成库，覆盖 11 个旧键。每份依次启动三次原生版，每次退出核对 22 个字段和旧库文件。检查重复历史的规范化与 12 项上限、两种预设版本、时间偏好、列宽、布局、编辑器的惰性路径、单独更改主题后的优先级等。图标大小 65 和 610 分别归至 80 和 256，异常材质回到纯色，旧的永久覆盖值归至停止并提示。自动使用已保存密码的键没有迁入。并发写入、旧版与原生版先后启动和失败保护另见 `settings_race`、`legacy_creation`、`profile_failure`。
- 第一次补测 `v20-sup-85-workbench_legacy_fields` 的三份旧窗口图全为单色。虽然字段断言通过，像素验收失败。保留原回执 `1a7b7e9300c2e423fcd1faf4b5a3684bec5c9d6ba81147aead3b2fa9b24f1184`。在旧窗口写入后等待一次绘制及原有的 800 ms 再取图，三组全部重跑。表中列第二次回执。
- P04 在空目录用独立资料及当次生成、明确输入的已知值。未加密包即使勾选保存也无条目。另一个加密包在提示后由测试先占用目标名，提交后报告同名冲突，原包、来源和已有目标不变。两项重启后密码本均为空，检查测试资料无相应明文或新库。原有手动选择、备注、取消和成功后保存见 `vault` 与 `vault_labels`。[旧版差异](passwords.md)单列。
- I07 在原位置依次放旧 ZIP、无效数据和新 ZIP。刷新失败时旧选区不能触发解压，恢复后只列新内容。D02 在累计上限为 3 项时打开有两项的外包和一项 CRC 错误的子包。首轮报错后重试出现累计限制，仍用同一恢复目录。跳过后只发布外包原有两项。
- D03 在 `deep_identity`、`deep_companion`、`deep_session`、`deep_records` 中复核多层同名、普通编号文件、继续、终止、失效历史与目录。`batch_deep/republish` 和 `partial_publish` 分别从尚未发布和仅发布一项的状态继续。独立目录取新名的处理不证明所有同名文件重存策略。
- M06 在 `rar` 以外使用五卷样本，缺三卷只有两份 REV 时明确提示仍需一份，未创建不完整的输出。补回一卷原分卷后重新启动，用两份 REV 重建两卷，打开恢复副本，五卷与参考集逐一相符，源文件未改。加密恢复仍需专项验证。

### 窗口与运行时

- S01 的主屏为 3840×2160，副屏为 2160×3840。两屏均为 144 DPI、160 Hz。测试窗口往返两屏，中途用中文字符消息输入、打开表单并调整尺寸。另测最大化、最小化、还原、中文筛选及预览。保留原件和显示模式。该数据不代表真实输入法候选、混合 DPI、贴靠和前台逐帧观感。
- L01 双栏本地与 ZIP 浏览的 10 张截图、审阅及取消的 5 张截图逐张核对。后者显示将合并两个文件夹并替换一个文件，目标变化后拒绝旧确认。没有执行实际传送。`evidence/ab21-f6-01/navigation/receipt.json` 摘要 `e399632fa1b053b20d7d8ef1b7ee10af547ae12634e0c6c6ca08b4d3f785a1b8`，`review/receipt.json` 摘要 `9946ebe4a9b0f6b4d9e69c41d00697d4bc878989bd3877471fbc2d84b8edbd4a`。
- `evidence/ab21-runtime-01/imports.json` 摘要 `f5a5dd5b1b6a491f68d823497ad03cc289f8453bb5287b1708fb11f9f91f6c7c`。复查便携包中 19 个 PE 的导入，主程序 27 个直接导入库。另用本轮 `runtime_modules` 复查首页、浏览、预览和 F6 稳定点。每次作业内仅主进程存活，分别记录 89、89、90、90 个系统模块，包内映像均只有主程序。没有发现 WebView2、Tauri 或 WebKit。短命子进程未在这四次快照中逐一采样。保留引擎附带的 x86 自解压模板，不属于工作台。
- [实窗设计复核](design-review.md)另列文件名显示与窗口布局。离线图册 `evidence/ab21-design-01/index.md` 有 21 行、41 张不同原图，摘要 `e21fadb5aa7fc600d0df6752fd1a99df97547dc9eb70057094803dd7f63f49b2`。

## 普通归档互读

`evidence/ab21-interop-01/receipt.json` SHA-256 为 `6a8002d92ca9a8561877f22365fa235d9f9c99bedc6455b8f2bfaab489d01d66`。0.18.0、0.20.0 和外部工具分别创建 ZIP、7z、TAR、tar.gz、tar.xz、tar.bz2、tar.zst、分卷 ZIP、分卷 7z，共 27 组。两个版本各自列出、检查、全部解压和选解。核对目录结构、每个文件内容、源目录及各分卷身份。另由 Windows tar 3.8.9 解出 21 组，独立安装的 7-Zip 26.00 解出 15 组，Python zipfile 做 3 组 CRC 检查。外部检查互有重合。共计 277 次命令调用，全部成功。压缩算法和引擎保持原有实现。Q01 的其余容器、错误码和平台边界按[迁移清单](parity.md)继续跟踪。

## 同机性能复核

[启动、进程树占用与命令行吞吐量](ab21-classic-performance.md)和[滚动、排序、搜索与弹窗](ab21-interaction.md)分别列出 AB21 的比较、退步与未测项目。对照均使用相同的旧版与本轮程序。

## 升级、回退和再安装

把 0.18.0 和本轮安装介质作为数据，按 [S07 普通文件演练](upgrade-rehearsal.md)操作受管文件。登记状态保存在内存中。35 份沿用、23 份替换、9 份新增、4 份退役。模拟升级失败还原 62 份旧版文件。升级、缺少主程序时的修复、移除失败回退、正常移除、重装各核对 67 份。3 份非受管文件不变。另核对升级 61、安装 78、移除 78，共 217 处模拟中断。未执行真实安装器、卸载器、文件关联或系统登记。

原始证据在本机 `evidence/desktop/ab21-release-01`。脚本与跨机器复测说明保留在源码。下列为该批文件的 SHA-256。

| 名称 | SHA-256 |
| --- | --- |
| cross-check.json | `8f7046b1a0c06a6b0fd12db155bbd550d23df654a0c0833eedfdd612f3e0ab4c` |
| review.md | `f7bf32bc0513ddd2294907153fcb7663fd8739d3d53cd43ddb636d629ab099e8` |
| hosted-plan/receipt.json | `f0ace214cdb89e895d52cabeb6b128069e8d244680168bf23cf20cf1b0e08d35` |
| upgrade/checks.txt | `5381c60f099ecefc9e72d996c92b2ef2f30bd8e703411a67fd13254e4329cdc2` |
| upgrade/receipt.json | `fc5974dd9d548cf43cb2ff8d64473f63d7b0739de87f9bf9d433951be96d4637` |
| upgrade/test.log | `4c84d94db1946c2826a2ed1b7d7cb93df5341f240b8cf319df0d1c3d41a18695` |

### 本机旧版只读核对

2026-12-30 16:04 UTC，在本机只读检查 0.18.0 的安装位置登记和卸载项中的九个预期值。名称、数据类型和内容符合旧版格式。对照 `scripts/native-deploy/legacy-0.18.0.sha256`（`029fdf9407049ea4bd4e8507cee198a3c7df3cfa74b12a8b4b7b19348602e444`）逐个打开列明的 62 个程序文件，全部摘要一致，无跳过。只读取清单指明的程序文件，没有遍历其他目录或检查个人配置。这支持本机旧程序与升级清单匹配。尚未执行安装、回滚、卸载、Explorer 注册或真实菜单调用。

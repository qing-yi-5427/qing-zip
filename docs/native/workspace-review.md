# 双栏导航、替换确认、跳过和创建回执

L01、L02 仍为 PARTIAL。本轮改动在 ab8 候选包之后。下列窗口结果来自 x64 Debug，不能代替便携版或安装包的验收。其他双栏操作见[浏览与文件管理](browser.md)。

## L01、L02 验收摘要

2026-12-30 UTC 复核 `086f8f2`。旧版参考 `e3aa609` 的 `file-workspace.js` 与 `workspace-keyboard.cjs`、`workspace-notify.cjs`、`workspace-tree.cjs`、`workspace-create.cjs` 和 `workspace-preserve.cjs`。回执按构建分开。早期的 `release-ab4-f6` 在替换保护、翻页和回执调整之前，历史导出证据不代表这些变更后的结果。下表不要求在工作主机执行特殊边界或真实双栏传送。

| 范围 | 证据与实际覆盖 | 未满足的验收 |
| --- | --- | --- |
| L01 本地与归档导航 | F6 两侧独立目录，路径、上级、后退前进、搜索、排序、焦点、键盘和懒加载树通过 `native/src/files/navigation.rs` 调度。`evidence/desktop/l01-navigation-03` 和 `-04` 实窗还原第 1002 项及筛选前的焦点，切换到 ZIP 中文目录并返回。 | 实窗补手输路径、不可读路径失败后恢复、远程位置、后台停用再激活及迟到结果。嵌套归档的显示链和真实路径分开后还需 F6 复验。 |
| L01 状态与并发 | `files/watch.rs` 检查激活代次、前台状态、当前请求及位置版本。`l01-native-01-1518.log` 覆盖探测与翻页分派，`l01-history-01-1518.log` 复核筛选、历史、取消与元数据变动。`evidence/browser-model/resume20-workbench_list_focus` 直接聚焦不改选区。 | 历史恢复不保留旧多选。仍需在大目录连续切栏和重读时核对键盘锚点、跨页选择及迟到探测，量测返回时间、空闲资源与取消延迟。 |
| L02 普通新建 | `workspace::create_item` 拒绝不合规名称并禁止替换。`evidence/browser-model/resume11-workbench_focus_windows/create_folder` 复核 F7 中文目录、重复取消、同名拒绝、原目录身份及技术详情。 | 新建普通文件需复验空内容、完整路径、同名拒绝、取消、重载与读回。新回执 `9c243ac` 目前只有内存证据，原实窗较早。 |
| L02 本地 → 本地 | `fs-copy` 和 `fs-move` 分开。选择、冲突、移动二次确认和部分结果有 `l02-model-03-1518.log`、`l02-core-02-1518.log` 与 `l02-skip-model-01-1518.log`。 | 未实测发布、跨卷移动、来源保留或中断恢复。需核对停止、跳过、更名及替换四种策略，失败不得误报源已移走。 |
| L02 本地 → 归档 | `archive-add` 和 `archive-move` 各自携带已审阅版本。源访问时间选项只用于这两条路径。`workspace.rs` 的 `local_handoffs_are_explicit_and_preserve_atime_is_scoped_to_archive_adds` 与 `l02-skip-core-01-1518.log` 复核请求和跳过计数。 | 需实测加入与移入后重新打开、CRC 与内容、写入前后版本、删除被拒或用户未确认删除时的源保留和部分报告。全跳过需证实归档字节未变。 |
| L02 归档 → 本地 | `archive-export` 限制直接子项。早期 `evidence/browser-model/release-ab4-f6/receipt.json` 核对普通导出、同名停止和保留两份。新版 `evidence/desktop/l02-private-02-1518` 核对替换数量、取消和目标被改写后拒绝。 | 新版未验证实际发布或替换。需核对多选目录合并、未加载的旧目标、取消、并发改写、未选条目及临时输出清理。 |
| L02 归档 → 归档 | `archive-copy` 使用独立的源和目标版本、编码及凭据，拒绝包内项目作为移动来源。模型 `both_ends_keep_their_own_version_codepage_and_session_credentials` 与 `reject_ambiguous_actions_and_entries_outside_the_current_parent` 覆盖请求边界。 | 实测不同编码、已有目录合并、同源目标拒绝、来源或目标中途变动、全跳过和部分写入。需分别重开两个包核对成员清单与源字节。 |

工作主机仅保留自建普通样本、已有证据与内存模型。涉及实际双栏传送、备用数据流写入、事务、链接、来源移除和特殊文件系统的验收集中在另行获准的可丢弃 Windows 环境。记录各次操作前后的对象身份、完整清单、内容摘要和实际引擎回执。取消或出错时同时核对两端。

## L01 分页和返回位置

`f4c9fe6` 让目录树和列表各自持有下一页的请求。菜单键打开当前栏菜单，选中“继续加载子目录”或“继续加载”后按 Enter。也可以按 Ctrl+PageDown。路径输入、搜索、弹窗和菜单优先处理自己的按键，树节点没有后续页时不会改为加载列表。状态栏向辅助技术报告左右栏、当前匹配数、已加载数与选择数。

- 追加前检查导航代次、位置、目录修订和游标。失焦和重新激活之间返回的旧探测结果或自动刷新结果都不能更新当前窗口。明确要求手动刷新的位置只提示暂停，其他本地探测异常会尝试刷新一次，避免让不可访问的旧条目继续可选。
- `ccdc59f` 按每次访问独立记住目录版本、总数、已加载页数、排序、搜索词、搜索前及搜索时的焦点。历史仍限制在 50 次访问，不保存旧文件列表、句柄、多选或范围锚点。后退、前进和历史菜单按相应记录恢复。上一级仅在此前父目录记录的焦点正是当前子目录时使用该记录。
- 返回时先重新读取首页。目录身份、写入时间或总数变化时只显示新首页并提示。其余情况逐页读取至离开时的页数，每页都核对目录版本和请求代次。焦点还需匹配路径、文件或目录类型和条目修订，不再匹配时不恢复焦点。读取或筛选取消后不会提交半成品。已开始的一次目录枚举仍可能在取消后完成，未实测超大本地目录中的恢复延迟。

| 核对 | 结果 |
| --- | --- |
| 定向模型与原生单测 | `evidence/desktop/l01-model-tree-01-1518.log` 1 项树游标异常，`l01-native-01-1518.log` 5 项激活代次、探测、分页目标与按键分派，`l01-history-01-1518.log` 5 项普通临时目录的分页、跨页恢复、筛选、同路径不同历史、取消和元数据变化，均通过。最后 5 项包含早先的 2 项本地分页测试。模型库和本地测试的 Clippy 检查通过，依赖项已有的未使用代码警告保留。 |
| 实窗发现 | `evidence/desktop/l01-navigation-01` 和 `-02` 使用 SHA-256 以 `9fbd0567` 开头的 Debug 构建。各 8 张截图。过滤后进入第 1002 个子目录，返回时只取首页，丢失焦点。旧脚本只核对了首页状态，该问题是在复核截图时发现的。 |
| 修复复测 | `evidence/desktop/l01-navigation-03` 和 `-04` 使用 `3ed3379f`，各 10 张截图及 `receipt.json`。私有桌面，独立 Job、配置和临时目录，144 DPI、160 Hz，客户区 1160 × 728 及 820 × 490 逻辑像素。两轮均用 Apps、↑、Enter 分别续载树与列表，用 UI Automation 检查第一批 1000 / 1003 项、搜索为零、下一页命中、进入子目录、返回后焦点为 `folder-1001` 且零选择，Esc 恢复为 `folder-0999`，后退前进保留各自状态。切栏进入 ZIP 中文子目录并返回。 |
| 异常与退出 | 在右栏进入子目录时，脚本只在自建父目录中另建一个空目录。再返回时提示“文件夹已更改，已从首页重新加载。”状态为 1000 / 1004 项，无旧焦点和选择。前后核对文件名、文件标识、ZIP 内容摘要和新增目录。两轮均正常退出，Job 内无残留进程。 |

组合键只有 Rust 分派测试，私有桌面使用单键消息。未模拟物理修饰键、远程存储、快速失焦重激活或迟到的真实 I/O，未执行特殊文件系统操作。显示器报告的 160 Hz 不等同于实测帧率。

## L02 替换保护范围

当用户在文件管理窗口选择“替换”并将文件复制或移动到本地时，之前只核对了目标目录本身。其他程序原地改写已有同名文件，目录修订和项目总数都可能不变。合并目录时，被替换的文件也可能根本不在当前页。

1. 现在先在后台核对选中项目，并将本次的来源、目标、方向、策略和两侧导航版本绑定到确认窗口。提示分别给出合并文件夹数和替换文件数。Enter 不会默认确认。取消会丢弃这次审阅。
2. 目标目录的所有已加载页都参与对照，排序、筛选、滚动位置不影响结果。未加载项目按预期输出路径单独检查，无需加载后续列表页。普通文件使用现有归档冲突检查的卷、文件 ID、大小、写入时间、ChangeTime 和属性记录。目录使用卷、目录 ID 和写入时间。此处只读取元数据。
3. 确认后重新核对。目标类型不一致、目录不可用、拒绝访问、目标版本变化、请求缺少必要确认或操作被取消时，准备阶段不发出写入请求。工作线程在收集实际来源后、第一次移动或写入前再次对照。归档导出经临时目录转交本地引擎时保留同一份审阅记录，来源密码不传给本地传送。
4. 只有清单内的同名文件允许替换。清单为空时，之后出现的新文件继续受禁止覆盖保护。私有副本完成原有完整性和权限检查后，在调用现有重命名接口前再读一次旧目标版本。若此时发现变化，停止后续操作。此前已经发布的项目仍按引擎原有的部分结果规则报告。

审阅仅在本进程中共享，不序列化到请求、偏好或历史。既有命令行调用保留原有语义。普通复制的停止、跳过或保留两份策略不构建这份清单。当前还保留本地移动和归档写入已有的独立来源检查。

## 额外开销及边界

- 本地来源只沿两边重合的文件夹向下检查。归档单文件直接投影到目标名称。仅在合并目录时才遍历已加载的归档成员表，按所选根过滤。未展开的隐式父目录同样计入。预检使用原有 256 层和 96 MiB 的路径及句柄预算，超限提示分批。确认窗口等待期间不保留预检打开的文件句柄。
- 目标清单构建、确认后复核和工作线程检查都会产生额外元数据访问。没有测量机械盘或网络共享下的耗时，也没有用这些诊断结果推算 Release 速度。
- 最后的版本读取和 Windows 重命名是两个步骤，仍存在很短的并发修改窗口。文件身份和时间等元数据也不提供逐字节相等证明。未增加事务、临时改名认领、原包删除或新的回滚机制。

## 本轮验证

| 环节 | 结果与证据 |
| --- | --- |
| 模型 | 21 项通过。原有本地 6 项及请求与回执 10 项，新增 5 项覆盖已加载但隐藏的目标、第 1001 项未加载的目标、目录合并下的改写、空清单与晚到文件、归档隐式目录及未选中项目。首次归档样本误用递归搜索，实际选中 3 项，已改为精确选择当前目录的子文件夹。最终日志为 `evidence/desktop/l02-model-03-1518.log`。 |
| 工作线程与发布前检查 | 4 项通过。包括固定目录版本的内存样本、只读复核前后的文件改写、目标类型错误或缺失，以及单文件和缺失子树不依赖完整归档遍历。测试直接调用检查函数，模拟来源节点和输出证明。日志为 `evidence/desktop/l02-core-02-1518.log`。 |
| 实际窗口 | 独立桌面和 Job，隔离配置及临时目录，144 DPI、160 Hz。两个 Debug 构建均通过。主窗 F6，选中带两级隐式目录的 ZIP 项，开启替换，验证 Enter 不提交、取消、再次打开、缩小到 820 × 490 逻辑像素。此时改写嵌套的同名文件，按下确认后看到“目标位置已发生变化，未执行操作。请刷新后重新确认。” 第二轮同时通过 UI Automation 读取合并和替换数量。两个窗口尺寸均已查看截图。 |
| 文件和进程 | 测试使用普通只读句柄阻止误删临时目标，并检查拒绝理由确为清单变化。取消、拒绝及正常关窗前后逐项比对文件名、文件标识和 SHA-256，临时目标保留外部修改，来源 ZIP 字节未变。正常退出后子进程为零。两个证据目录 `evidence/desktop/l02-private-01-1518`、`evidence/desktop/l02-private-02-1518` 各有 5 张截图和 `receipt.json`，主程序 SHA-256 分别以 `9ea52cc4` 和 `6a399766` 开头。已核对并清理第一轮 17 份可再生成的独立副本，保留构建和运行摘要。 |

未执行实际文件替换、移动、来源删除、事务、EFS、备用数据流写入、链接及其他特殊文件系统实测。以上结果也没有覆盖全部传送方向和断电恢复。

## L02 同名跳过与部分移动

本地添加到归档和归档之间复制时，旧回执只给出目标路径。全部同名时即使没有修改压缩包也会显示完成，并让相关窗口重新加载。`7c12cea` 和 `85974ef` 修正了这两种操作的反馈。

- `archive-add` 在已确定跳过的顶层项目处直接计数，不为统计额外读取内容。嵌套项目和 `archive-copy` 共用投影阶段的冲突处理。两个目录相遇时继续合并，文件冲突或类型冲突被整项跳过时计一次，不虚构未遍历的子项数量。写入数是交给编码器的文件与显式空目录数。
- 保留 `updated` 兼容已有调用方。无跳过时保持原返回。有跳过时增加 `written`、`skipped`、`target_committed`、`partial` 和 `summary`。成功写入后才报告写入数量。全跳过沿用已有提前返回，不创建替换输出。原有移动证明、删除、压缩更新模式、提交和失败路径不变。
- 双栏状态条直接区分“已跳过 2 个同名项目，压缩包未修改。”与“已写入 3 项，跳过 2 个同名项目。”访问时间警告仍在详情中。只有非移动请求中目标路径完全一致、明确零写入并且未提交的跳过回执才省去本次失效通知与重载。取消、失败或回执不一致仍触发刷新。

本地移动后，留在原处的文件夹中可能已经移走部分子项。附加数据未合并时提示核对来源和目标，只有复制文件数或新建目录数大于零时才报告已保留副本。模拟部分移动时保留已移动数、跳过数、未完成的来源及其原因。

## L03 创建与清除回执

`9c243ac` 在请求提交时保存目标文件夹、名称和对象类型。新建普通项目核对回执路径、名称、文件或文件夹类型、非链接标记、大小字段及非空版本。创建链接核对输出路径、链接类型与来源。Windows 目标按路径组件比较，WSL 目标按完整文字比较。确认阶段不重新打开输出，也不跟随链接。回执缺失或冲突时保留表单，提示核对目标文件夹。

修改链接时仍核对路径、卷、对象和类型。清除需要 `removed: true` 和显式 `receipt: null`，遗漏字段不会视为确认。创建链接的回执只有路径、目标与类型，无法单独据此证明实际文件身份或链接内容。

## L03、L04 隔离验收条件

当前状态均为 NOT RUN。只允许在另行获准的可丢弃 Windows 隔离环境中执行以下真实文件系统验证。使用独立配置和合成样本，禁止映射宿主工作目录或真实用户数据。先记录系统版本、文件系统、权限、程序及引擎摘要，再留存各轮窗口、UI Automation、操作回执、独立文件清单和内容摘要。单纯的 JSON 校验不能替代以下验证。

| 场景 | 待验证行为 |
| --- | --- |
| 链接 | 分别核对硬链接、文件及目录符号链接、目录连接和 WSL 链接的原始目标、对象身份、权限拒绝与同名保护。检查改名、刷新、原位修改、对象更换时的旧草稿及只读状态。清除后保留原项目，失败或结果不明确时不自动重试。 |
| 流清单与导出 | 检查空清单、长名称、重复输出、大小与分配空间、选择上限、映射刷新及取消后的部分输出。逐一核对来源未变、同名目标未覆盖、已发布文件与选中流的摘要一致。仅在全部选中流获得所需读保护后开始输出。 |
| 内容版本 | `inventory_revision` 使用卷、对象、创建时间、属性、文件长度和最后写入时间。导出时重新检查所选名称与长度并验证复制内容。清单阶段没有读取每个流的内容摘要，尚不能证明在选择与导出之间发生的同长度改写一定能被识别，尤其在相关时间戳恢复时。 |
| 辅助技术 | 核对不同缩放下的长名称、选择数、光标、改名和刷新公告。原流表用勾选状态计算辅助技术焦点优先级。`d556427` 将选择与光标分离，保留声明列表时的对话框作用域。UI Automation 的 Focus 只移动光标，Click 才触发勾选。需在多窗口、多选、未勾选行与刷新时核对真实焦点和选择数公告。 |

L02、L03 的纯内存复核覆盖冲突计数、工作线程回执、状态条、刷新判断和创建及清除回执。2026-12-29 x64 Debug 的结果见 `evidence/desktop/l02-skip-core-01-1518.log` 与 `evidence/desktop/l03-receipts-01-1518.log`，分别为 2 和 13 项通过。另有 12 项模型验证通过，见 `evidence/desktop/l02-skip-model-01-1518.log`。L04 的 2 项纯内存测试见 `evidence/desktop/l04-focus-01-1518.log`。只检查焦点优先级和请求分流，尚未在实际流清单中使用 UI Automation 或屏幕阅读器。未用真实归档提交、链接或流导出验证这些新增路径。日志包含引擎已有的未使用代码警告，原生测试同时提示 `proc-macro-error2` 未来的编译兼容性风险。

## 定向复验

在仓库工作树内设置独立临时目录，将 GUI 测试指向可信的本地 x64 原生构建。截图输出必须是新目录。引擎测试按模块精确筛选，不在工作主机运行整个引擎测试集。

```powershell
$scratch = New-Item -ItemType Directory -Path (Join-Path 'evidence' ([guid]::NewGuid().ToString()))
$env:TEMP = $env:TMP = $env:TMPDIR = $scratch.FullName
cargo test --offline --locked --manifest-path native-model/Cargo.toml -j2 --lib tree_paging_ -- --test-threads=1
cargo test --offline --locked --manifest-path native-model/Cargo.toml -j2 --test local -- history_ navigation_commits paging_ --test-threads=1
cargo test --offline --locked --manifest-path native/Cargo.toml -j2 --lib -- files::watch::tests:: files::commands::tests::paging_ files::keyboard::tests::paging_ --test-threads=1
python -B -X utf8 scripts/native-bench/files_navigation.py --candidate native/target/debug/qing-zip.exe --out (Join-Path $scratch.FullName 'navigation') --debug
cargo test --offline --locked --manifest-path native-model/Cargo.toml -j2 --test replacements --test local -- --test-threads=1
cargo test --offline --locked --manifest-path qzip-rs/Cargo.toml -j2 --lib engine::file_workspace::review::tests:: -- --test-threads=1
cargo test --offline --locked --manifest-path qzip-rs/Cargo.toml -j2 --target-dir qzip-rs/target --lib workspace_skip_receipt -- --test-threads=1
cargo test --offline --locked --manifest-path native/Cargo.toml -j2 --target-dir native/target --lib files::receipt:: -- --test-threads=1
cargo test --offline --locked --manifest-path native-model/Cargo.toml -j2 --target-dir native-model/target --test workspace -- --test-threads=1
cargo test --offline --locked --manifest-path native/Cargo.toml -j2 --target-dir native/target --lib stream_focus_ -- --test-threads=1
python -B -X utf8 scripts/native-bench/files_review.py --candidate native/target/debug/qing-zip.exe --out (Join-Path $scratch.FullName 'review') --debug
```

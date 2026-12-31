# qing-zip Windows 原生版迁移验收清单

基线为 `e3aa609c779e430669dd184e6134704f172bc8ba`（v0.18.0，x64）。本清单将原版的行为、边界条件与新版本验收分开。所有行均保留独立 ID，便于跨提交补证据。列出的脚本和测试是**基线契约来源**，未自动证明 GPUI 实现通过。原文件可用 `git show e3aa609:obz-gui/frontend/app.js` 等命令读取。

## 如何核销

- 在重构 worktree 根目录执行 `python scripts/native-bench/inventory.py --check`。它从固定 Git 对象检查命令映射、脚本、偏好、创建格式和测试文件，不能代替运行验证。加 `--out evidence/native-scope.json` 可保存命令引用行号和源文件索引。输出文件必须尚不存在。
- 状态列记录新版本的整条路径。`NOT RUN` 表示未取得相符的原生验收证据，`PARTIAL` 表示仅覆盖部分，`FAIL` 表示观察到失败，`SKIP` 或 `BLOCKED` 必须说明原因。`PASS <报告位置>` 必须指到含版本、环境、样本、步骤和结果的回执。只跑模型或引擎测试不能核销界面交互。
- 用临时目录、独立配置、固定输入字节和独立目标进行旧版与新版对照。记录实际文件树、内容哈希、原件最终状态、错误消息、退出码及测试程序身份。失败、取消、重复操作、竞争和重启后状态同样要核对。不要把真实密码、用户路径或编辑内容附到回执。
- 带「隔离」的项目仅能在获准的可丢弃环境运行。工作主机不能实测 ADS 写入、事务或特殊文件系统边界。本次不注册关联、不覆盖安装、不修改主线，不执行会改动用户剪贴板、回收站或外部应用的测试。旧测试脚本先审读适用范围，不能整套无筛选执行。

### 首次工作台复测涵盖的部分

[3bb21f9 工作台 Release 对照](ab-workbench-3.md)仅支持下列部分路径。各组完整验收标准仍以下表为准。尚未用最终候选复测，不把子集通过当作整项通过。

- I01、I04 观察到无参数主页的入口和通过本地绝对路径打开单个 ZIP，未验证第二实例转发与混合投递。
- B02、B03、B04 验证 121 项和十万项详情列表、按名称倒序、缩小还原、搜索唯一结果和清空恢复。子目录混合、图标网格、跨标签竞态和其他列尚待核对。
- E01、T01、S01、S02 验证标准解压菜单及弹窗、Esc、工具箱切换、浅深主题和部分 UIA 焦点。解压弹窗初始焦点存在差异。工具执行、全键盘、读屏与跨屏输入需单独验证。
- S06、Q02 有保留原包的独立快捷路径、完整成员集和逐文件内容回执。未执行回收、真实外壳关联、特殊边界和故障注入。
- C03、Q01、Q05 有候选打包期 ZIP、7z 的普通命令行往返、冲突及截断包检查，便携包和安装包的离线内容核验。未验证完整 GUI 格式范围、安装及升级。
- Q03、Q04 有同机 x64 Release 计时、进程树计数与独立桌面原图，启动组有编译器干扰。真实前台帧呈现、物理输入和完整任务链仍待验证。

### 工作台与文件管理回归

[Windows 回执索引](windows-evidence.md)按 x64 Debug 两个构建和 x64 Release ab4 一个开发候选分列。两批各自覆盖 39 个场景，均正常退出。复测同一场景只按一条功能路径核销。下列范围补充上轮已记录的部分，完整标准仍按各 ID 判断。

- I04、I06、J04 验证相对路径二次投递、标签复用、未保存时到达的新投递、子窗口存活和最近列表排除内层临时包。混合来源、超量投递、全部失效路径和最近列表持久化未覆盖。
- B01–B09 的树、平铺、十万项视口、列、搜索、选区、标签、重读、编码和属性有[逐项浏览实测](browser.md)。B10 仅模型检查。真实外壳接收、拖出、剪贴板与定位仍为未测。
- C01–C03、C06、C09 验证 ZIP 创建、文件与文件夹分包、已知密码创建和重读、中断后仅重试余项。未覆盖全格式、全部确认与错误组合。
- E01–E03、E05、D01、J01、S03、S06 验证临时输出、取消并换目标、跳过后仅重试跳过项、递归快捷保留原包、任务详情及[旧设置迁移](upgrade.md)。未执行自动回收、安装或系统关联变更。
- M01–M03 验证添加失败保留草稿、同步删除重审、改名及删除取消。只覆盖普通 ZIP，未验证全部写回策略与注释。
- N01–N04 的[嵌套与编辑会话](sessions.md)含三层 ZIP、冲突保留、跨标签、受控编辑器与重启。系统编辑器、原生文件对话框及另存全部异常组合尚未覆盖。
- P01、P02、P05 验证中文文本、PNG、已知密码请求与取消，不据此推断密码本持久化、所有编码或缓存上限。空格预览与基线键位差异仍须单列评估。
- L01、L02 的[双栏实测](browser.md)覆盖 F6、普通 ZIP 输出至本地、保留同名文件、翻页与新建目录。反向复制、移动、远程探测未覆盖。L03、L04 只做内存请求和静态复核，特殊边界仍留在获准环境。

### ab4 计时与后端补测

- B08、E04、M05、M06 有[旧编码、选区故障、救援及 RAR 补卷的 CLI 证据](windows-evidence.md#补充后端验证)，只覆盖已列出的后端行为。换包、补卷和恢复向导的完整界面验收仍需独立回执。
- Q03、Q04、S02 的[ab4 同机 A/B](ab-workbench-4.md)补充了主页入口、启动到首次排序结果、空闲资源、首次解压焦点与独立窗口峰值诊断。命令行耗时与首窗仍有回退，普通及十万项启动包含编译干扰，实际前台帧时间尚未核验。

### 预览与安装包定向回归

- P01–P03、P05 的[预览专项](preview.md)已在 x64 Debug `21b279b3…` 复核 6 组私有桌面回执及 50 张截图。涵盖五种文本编码、原始字节导出、读取上限、图片顺序与坏图隔离、124 项图库、最小化与恢复、跨标签同名图片、修改普通 ZIP 后拒绝旧清单，以及已知密码变更后清空正文。`evidence/browser-model/preview-3/workbench.json` 的 SHA-256 为 `d57fb873f0ced23b2730e3264566331f3d049f478891b419cb0b835278244550`。
- P03 另有 10 项 UI 逻辑和 19 项预览服务测试，后者已含在 139 项安全筛选清单内。策略检查使用注入的版本令牌。外部查看器、来源标记、系统剪贴板、真实策略变更和所有缓存峰值均未实测。图库首屏已有 ab5 和 ab6 的 Release 实测。普通 Store 和 Deflate 小图各 7 对，完整 28 图出现时间中位数约 942 ms 降至 167 ms，新增进程数由 76 降至 6。仅限满足资格的输入，另有 9 项读取器一致性测试。
- Q03、Q04 的 [ab6 同机对照](ab6-interaction.md)使用同一 x64 Release 的 121 项和十万项归档，逐端各 10 轮。44 次启动、480 次定时动作、120 张截图与 3 份无声录像的回执已离线复核。首个窗口句柄较晚，首次内容与首次排序较早。七组后台 DXGI 跟踪都受遮挡，未核实物理帧间隔、高刷跟随或跨屏体验。
- Q05 的[打包与许可检查](packaging.md)核对 NSIS 输入、资源、14 份独立许可与来源文件和实际构建来源。ab6 从干净提交 `bd54fa5` 构建，核对 61 个便携文件、三个成品摘要、两个 ZIP 的 CRC 及 GPUI 单补丁源码。后续双补丁只核实来源和 6 项 GPUI、6 项构建回执测试，待独立候选。未实测安装升级和签名。
- S07 有 11 项安装辅助程序内存测试、脚本展开检查和 4 组临时目录模拟。文本占位文件实际经历复制、升级、失败恢复、移除与重新放置，保留词典、配置、笔记和额外组件。模拟的安装信息只存于内存，真实安装、卸载、快捷方式和关联仍为 `NOT RUN`。

- x64 Release ab5 另有 `preview-ab5`、`integrity-ab5` 合计 10 次启动和 72 张截图。实际复核发现 744 × 524 逻辑像素窄窗末行被遮挡、CRC 提示仍含英文控制台日志。`b5a4c63` 后在 Debug `7e555723…` 复测 6 组和 29 张截图，另核实最小化期间改写原包后拒绝旧内容。`evidence/browser-model/integrity-debug1/workbench.json` 摘要为 `658515c8827d42e8c016e58e498aaf54137430811848633c9d6282f000714181`。
- x64 Release ab6 在 `preview-ab6`、`integrity-ab6`、`formats-ab6-r2` 复测 14/14 组，20 次启动、104 张截图。涵盖上述两项修复、10 种图片后缀的预览与缩略图、59 种文本文件名及逐项界面校验。AVIF 使用独立 WIC 参考值，首轮 Pillow 色值差异和完整复跑方法见[预览专项](preview.md)。恢复窗口后异步复核完成前的瞬时显示仍需单独检查。

### 密码本、范围输入与投递

- P04、P05 的[密码本与手动重输](passwords.md)以 x64 便携版 ab5 核对五个密码本场景及保存偏好，以后续 Debug 核对三组范围选择、加密头及可选根包输入，并检查六条记录与手调尺寸。只接受手工单条选用，未开放自动遍历。仍未核验真实既有密码本升级、跨账户行为、全部格式的手动重试和进程内存清理。
- [投递和快捷解压](desktop-integration.md)在 ab5 复跑 19 组，含一次单包手工重输和一次深度节点手工续接。未注册或修改系统右键菜单。

### 压缩选项与预设

- [压缩选项回执](creation-options.md)在同一 ab6 便携版通过 19/19，25 次启动、60 张非空原图。C05 核对越界参数拦截、三卷固实标记、字典和从首卷还原完整内容。仍缺实际线程与块上限和缺卷等边界。
- C07、C08 在 ab5 的右键直达窗口退出后丢失偏好和预设，原失败保留。修复后 ab6 在工作台和直达窗口均成功保存，重启回读、套用、创建和删除预设通过。时间保护失败、旧版所有格式及并发编辑尚未穷举。

### 首轮恢复和工具实窗

- [恢复与工具证据](recovery-tools.md)覆盖 I07、M05–M07、J02、T01–T06 的部分真实行为。独立窗口中核实了损坏 ZIP 的选取救援、RR / REV 恢复副本、改正缺卷位置、恢复后重打包、多个校验算法、清单异常、分割合并以及取消与后台任务。各行仍保留未验证边界。

### 并发与退出

- J03、J04 的[并行解压实窗](ab-workbench-5.md)覆盖两个任务运行时打开第三列表、阻止第三次解压、路径重叠后改选、只取消先启动的一项和退出确认。程序退出后检查原件、目标目录及进程树。更复杂的跨窗口冲突和异常中断仍待核对。

### 设计复核与已知密码

[设计和创建路径复核](design-review.md)记录 C02、C06、C09 的二次确认、11 组加密参数实际回读、错误输入验证，以及 S01、S02、Q04 的主题、窄窗、读屏名称和文件图标。窗口实测使用私有桌面，未扩大到系统剪贴板或其他应用。

### 第六轮编译和定向复核

- [第六轮回执](ab-workbench-6.md)区分原生 Release 上的 C03、C04、压缩选项与之后的调试构建。C01、C02 已复测来源消歧、键盘批选、长路径、改名和相撞目标。J03 中两项早期回归保留，后续调试版四项重放通过。
- [投递与首包](desktop-integration.md)覆盖 I02、I03、I05、B10 的混合投递、目标分流、提前列表、导出与隔离剪贴板。仍需验证真实 Explorer、系统剪贴板和外部接收方。相关启动测试为功能证据。
- [关联和菜单检查](menu-review.md)覆盖 S04、S05 的 39 个纯逻辑、内存注册表和普通文件队列场景。未改本机关联及默认应用，未在资源管理器实装验证。

### 第七轮发布构建与后续变动

- [第七轮回执](ab-workbench-7.md)在同一干净 Release 上重跑创建、预设、加密、会话、工具及并发等 18 组，共 127 项。独立比对安装程序、卸载程序与应用的 12 档图标。安装和关联仍待隔离验收。
- [另存为](save-as.md)在后续调试构建验证 B10、M04 的普通保存、取消、冲突、来源变化和内层文件另存。未重放中断写回。

### 0.20.0 本地候选

[同一构建的分批结果](v0.20-validation.md)按实际到达的入口逐组列出。B01 结合 4,096 层和别名的模型测试、真实空目录和隐式目录、十万目录树滚动、键盘折叠、17 层重名导航与回根核销。屏幕阅读器和跨屏显示仍独立验证。I03 的应用内 OLE 接收端和退出行为已有回执，仍缺来自真实 Explorer 的拖入。S07 仅将内存登记配合真实文件的升级、失败回退和重装计入部分覆盖。

[第十一轮回归](ab-workbench-11.md)复查了第十轮后的长名称、目录切换和任务进展。T02 按[校验值及编辑菜单](fields.md#t02-校验值)核销，复制和粘贴使用独立进程内的文本槽。S03、S06 的异常配置、取消及继续按默认值处理见[设置不可用](fields.md#s03s06-旧设置不可用)。系统交互及其他范围仍逐项保留。

[第十二轮前专项复核](before-ab12.md)补上 B02 的网格坐标和非空像素、B03 的缺值与排序、B04 的相对路径和还原、J02 的第十三次提交与回执生命周期、J03 的重叠任务与取消。它们按本表的普通文件范围核销。实际显示器上的动画、修饰键、跨屏及特殊文件系统另列，仍未核销。测试桌面受到限帧时，仅记录功能和文件结果。B08、C09、E05、P01 以及升级路径等仍要核对同一新版 Release。

[第十三轮完整首轮与额外回归](ab-workbench-13.md)记录 445/446、转交失败及额外发现。C05、M07、P01 在列出的普通范围核销。C03 已有 20 种格式的创建和读回，待逐项补受限选项的控件检查。B08 的修复换源、E01 的深度范围、E02 的手动偏好、E04 的重复选解和 T01 的焦点已提交修正，各自需要核对同一后续 Release。

[第十四轮首轮和扩展回归](ab-workbench-14.md)记录 457/457 与后续发现的旧内包、同步预览、写回确认范围和焦点问题。B08、D04、D05 有普通文件实窗证据，持锁与过期版本另有定向测试。该轮未覆盖第十五轮的扩展计划。

[第十五轮](ab-workbench-15.md)首轮 500/500。[第十六轮](ab-workbench-16.md)首轮 525/525，I04、I05、B06、B07、N02–N04 核销报告中的普通范围。系统关联、慢网络、无版本清单实窗和非受控编辑器等仍按报告中的限制处理。

[第十七轮](ab-workbench-17.md)首轮 546/550。M05 核销普通范围。快捷创建队列、四种注释场景与深度续跑通过。B05 菜单关闭后焦点、E05/J03 从任务页取消后的输出提示未达预期，M07 有一次清理期间超时。仍保留对应报告中的原有结果，判断当前候选需查看后续整组复验。

[第十八轮](ab-workbench-18.md)中断。补测发现旧基础预设与高级预设时间设置存在误用，C04、C08 的原结论未覆盖这些旧版路径。S03 和 C07 的两个提交顺序也需新版本验证。第十九轮增加兼容性组，使用新程序重新判断。

[第十九轮](ab-workbench-19.md)首跑 573/573。[第二十轮](ab-workbench-20.md)首跑 587/588，M02 与 N01 的普通范围通过。B08 发生一次 CP932 文件已选中后未进入预览，保留第十四轮结果，当前重新列为部分核验。

[第二十一轮实窗与专项](ab-workbench-21.md)保留首跑 601/602 和同包复测。B08、B09、E01、M03、P03、T01、T05 核销报告中的普通使用范围。旧配置字段、未使用密码时不保存、深度重试、缺少恢复卷、双屏移动、运行模块、三方互读与实际升级边界另列。Q03、Q04 见[同机资源与吞吐](ab21-classic-performance.md)和[锁屏下排序与检索](ab21-interaction.md)。十万项仍有响应退步，实际呈现、物理输入与系统入口仍待验证。

[第二十二轮](ab-workbench-22.md)原清单首跑 602/602。按[剩余场景](ab22-remaining.md)保留 40 条 PARTIAL。Q03、Q04 的[启动与资源](ab22-classic-performance.md)、[实窗交互](ab22-interaction.md)分别列出观察条件和失败的批次。锁屏下的 UI Automation、离屏取图、被遮挡的呈现调用都不能证明真实可见窗口的物理响应。39 条 PASS 的范围和引用仍按原验收标准。L03、L04 未在工作主机运行，P06 不交付。

[第二十三轮](ab-workbench-23.md)首轮 605/605。I06、L01、D01、D03、E02 增补同名记录、双栏地址、跳过原包、续接历史与长路径的断言。Q01、Q05 增补[27 组互读、18 组命令行和源码复编](ab23-compatibility.md)。[补充证据与边界](ab23-remaining.md)列出实际 Windows 系统操作和未验证项。保留 39 条 PASS、40 条 PARTIAL、L03 和 L04 两条 NOT RUN 及 P06 一条 BLOCKED。


## 范围与入口

原版注册了 97 条命令。`index.html`、`tools.html` 共引用 21 个不同 JS 脚本。第 22 个脚本 `file-workspace.js` 有独立业务和测试，但两处 HTML 均未加载，且 `app.js` 未挂载该模块。L 组单列其源码和命令兼容性。`open_tools` 有独立窗口构造代码，活动入口实际使用 `showTool` 与 `tools.html` 的内嵌工具页。原生实现可以换呈现方式，但调用来源、作用对象、错误、返回和焦点必须保持。

### I · 启动、投递与打开

| ID | 基线入口 | 需观察的原生验收结果 | 基线证据 | 状态 |
| --- | --- | --- | --- | --- |
| I01 | 无参数启动、文件页、从路径打开 | 显示打开和新建，支持挑选多包、粘贴路径、取消文件对话框。易混淆格式有“所有文件”。无效、无权限、丢失和过大目录显示可理解原因。 | app.js 130、1923–1995，archive-open-error.cjs | PARTIAL |
| I02 | 首页选择、拖入混合来源 | 归档可浏览或进入深度，普通文件和目录进入创建，无法识别逐项给出跳过、尝试打开、深度或压缩。可整组打包、复制诊断，单家族 REV 进入 RAR 恢复。按原选择顺序处理，取消后迟到结果不打开。 | home_intake.rs，app.js 1996–2259，home-intake.cjs，check-hosted-home-drop.py | PARTIAL |
| I03 | 已有归档或弹窗上的拖放 | 区分打开、添加到当前包、压缩来源、输出文件夹和其他投递区，拒绝不合适的操作。退出目标、失焦和 Esc 清空悬浮状态。源列表去重并按类型显示，不递归扫描全部输入。 | intake.js，app.js 5470–5507，drop-inputs.cjs | PARTIAL |
| I04 | 双击、命令行、第二实例 | 绝对及相对路径按发送方目录解析。首实例和后续投递有序、去重，已有归档激活对应标签。过滤 URL、设备路径、控制符和无效来源，普通启动超过 1024 项与 Shell 超过 128 项不静默截断。空闲时排空队列。 | instance.rs，shell-queue.cjs | PASS [普通范围](ab-workbench-16.md#普通范围验收) |
| I05 | 预先读取首包 | 在窗口创建时并行准备合格的本机首包。旧约束含 ZIP 中央目录 32 MiB、128000 条、7z 1 MiB、最长 10 秒。再查文件身份、创建/修改/变化时间和长度，换包、过期、无人认领和关闭时释放。网络盘不阻塞首窗。 | startup_listing.rs，archive-listing.js，secondary-listing.cjs | PASS [普通范围](ab-workbench-16.md#普通范围验收) |
| I06 | 最近记录 | 只保留最近 12 个规范化归档，重复置顶，内层临时包不记录。右键移除单项、清空、失效路径提示，回收后删除对应记录。重启后复查。 | app.js 1869、5123–5133 | PARTIAL |
| I07 | 打开失败及分卷 | 提示首卷、缺卷、后续卷、密码、访问限制、损坏、超限。能选择分卷目录再检查，支持修复的包才提供对应入口，失败后不把旧清单当新包。 | volume_set.rs，archive-recovery.js，archive-open-error.cjs | PARTIAL |

### B · 浏览、显示与选择

| ID | 基线入口 | 需观察的原生验收结果 | 基线证据 | 状态 |
| --- | --- | --- | --- | --- |
| B01 | 文件列表、目录树、面包屑 | 真实目录及无显式目录条目的父级均能展开。路径分隔符、前导 ./、同名文件夹、空目录、超深树和根返回正确。树与主列同步，键盘折叠和聚焦仅移动目标节点。 | app.js 159–265、3850–3926，archive-tree-window.js，archive-tree-window.cjs，folder-tree.cjs，tree-keyboard.cjs，folder-projection.cjs | PASS [目录树与导航](browser.md) |
| B02 | 详细列表、平铺和大图标 | 行和网格均按视口渲染。图标尺寸 80–256，调整列数时不丢焦点。滚动首尾、十万条、多标签、缩放和密度切换无空洞或选区错位。 | archive-row-window.js，archive-icon-window.js，archive-row-window.cjs，archive-icon-window.cjs [格式字标](design-review.md#列表和大图标中的格式标记) | PASS [网格与视口](before-ab12.md#浏览与返回焦点) |
| B03 | 列设置与排序 | 名称必显，支持压缩后大小、大小、类型、修改/创建/访问时间、CRC、方法、加密、属性、注释，顺序与宽度可改，有全选、默认、适应及横向滚动。缺值、共享压缩、未知大小与真实零值区分，隐藏排序列后回退，所有标签一致。 | archive-columns.js，archive-columns.cjs，archive-metadata.cjs，app.js 51–100 | PASS [列值、切换与排序](before-ab12.md#浏览与返回焦点) |
| B04 | 搜索当前目录及子目录、全包 | 以目录相对路径匹配，支持中文和大小写。输入变更、切换目录、切换标签或取消后不接收过期结果。清空复原起点，定位单项进入所在目录。十万条搜索、平铺和排序不阻塞输入。 | app.js 265–475，large-search.js，large-search.cjs，check-reviewed-desktop.py | PASS [搜索范围和还原](before-ab12.md#浏览与返回焦点) |
| B05 | 鼠标、键盘和右键选择 | 单击、勾选、Ctrl 切换、Shift 区间、Ctrl+Shift 追加、全选、反选、名称通配、同类型、右键保留选区及上下文菜单均正确。计数、半选、焦点和锚点在虚拟行卸载后有效。 | app.js 3964–4161，file-keyboard.cjs，reviewed-selection.cjs | PARTIAL |
| B06 | 标签页 | 打开多个不同包，切换、循环、关闭本项/其余/全部。每页保留目录、排序、查询及起点、平铺、视图、图标大小、选择、焦点、折叠项、横纵及树滚动、密码、编码和版本。关闭后释放缓存并聚焦邻项。 | app.js 5134–5247，archive-tab-focus.cjs，nested-tabs.cjs | PASS [普通范围](ab-workbench-16.md#普通范围验收) |
| B07 | 编辑后重读、手动刷新 | 被替换、修改或清单过期时不得用旧选择变更新文件。刷新后保留仍有效的目录与视图，失效目录回根。重读失败可重试，未获得版本的列表只用于浏览。 | reviewed_input.rs，reviewed_operations.rs，reviewed-selection.cjs，check-reviewed-desktop.py | PASS [普通范围](ab-workbench-16.md#普通范围验收) |
| B08 | 文件名编码 | 自动检测和 65001、936、950、949、932、437、866。候选示例和最多 8 个预览名可核对，只影响当前包。正确编码贯穿预览、提取、测试、改名和删除，错误预览不应用。 | app.js 3582–3620，zip_names.rs，check-release-compatibility.py [编码示例](browser.md) [待查预览](ab-workbench-20.md#预览首次失败) | PASS [普通范围](ab-workbench-21.md#普通范围验收) |
| B09 | 单项、多选与归档属性 | 精确大小、共享压缩、未知数、加密项、原始时间与本地显示。重叠目录不重复计数，读取实际格式、分卷、固实、层次、偏移、块与物理大小。部分属性有提示，关闭能停止慢查询。 | archive-properties.js，archive-properties.cjs，archive_properties.rs | PASS [普通范围](ab-workbench-21.md#普通范围验收) |
| B10 | 复制、拖出、另存及定位 | 复制文件与复制完整路径分开。导出前校验来源和选区，失败或取消清理准备内容，OLE 和剪贴板在真实接收方验证。另存和复制不得覆盖既有文件，分卷提示限制。打开所在位置定位已存在的文件。涉及系统剪贴板及外部应用的部分使用隔离环境。 | desktop.rs，drag.rs，drag_completion.rs，drag-preparation.cjs，check-hosted-drag-out.py | PARTIAL |

### C · 创建与预设

| ID | 基线入口 | 需观察的原生验收结果 | 基线证据 | 状态 |
| --- | --- | --- | --- | --- |
| C01 | 新建、粘贴、添加目录、右键压缩 | 文件和文件夹可混选，已压缩文件可原样收入。来源列表支持追加、选择、批量移除、键盘、滚动和重名来源消歧。别名只更改包内名称并保持与来源一一对应，原件内容不变。 | intake.js，input_aliases.rs，compression-form.cjs | PARTIAL |
| C02 | 名称、保存位置、单独压缩 | 建议名、扩展名替换、另存、文件夹拖入和“每个来源单独压缩”联动。相撞目标、分卷或多输出先核对计划，修改输入后重新核对。输出在来源目录内、无效名称、已存在目标和竞争不能破坏原件。 | app.js 2259–2674，compression_outputs.rs，check-create-error-focus.py，creation_safety.rs | PARTIAL |
| C03 | 创建格式 | 逐一验证 `zip`、`7z`、`zipx`、`tar`、`tgz`、`tbz2`、`txz`、`tzst`、`gzip`、`bzip2`、`xz`、`zstd`、`brotli`、`lz4`、`lz5`、`lizard`、`wim`、`sfx`、`iso`、`lzh`。单流只收一个文件，受限格式禁用不适用选项，外部兼容工具解出完整内容。 | app.js 27、2575，compression-options.js，zipx_write.rs，check-archive-interop.py | PASS [普通范围](ab-workbench-15.md#普通范围验收) |
| C04 | 级别和方法 | 仅存储与 Store/Copy 双向同步。ZIP 支持 Deflate、Deflate64、ZSTD、Store、BZip2、LZMA、PPMd，ZIPX 支持 XZ、Store，7z 和 SFX 的方法各按实际能力。Brotli、LZ4、LZ5、Lizard、LZH 等按格式限定级别。查看归档真实算法。 | compression-parameters.cjs，compression_options.rs，advanced_compression.rs，check-create-store-gui.py | PASS [0.20 归档创建复核](v0.20-validation.md#归档创建复核) |
| C05 | 分卷与高级参数 | 分卷 MiB、1–256 线程、字典、字长或阶数、固实和块上限随格式约束。保存前拒绝溢出或不支持的组合。多卷按首卷测试并完整还原，缺卷要解释。 | compression_parameters.rs，advanced_compression.rs，check-create-helper.py | PASS [普通范围](ab-workbench-13.md#普通范围验收) |
| C06 | 加密创建 | 密码确认、显示隐藏、算法和 7z 文件名加密。ZIP AES256/192/128 或 ZipCrypto，ZIPX 不提供 ZipCrypto。切换至不支持格式不能悄悄去除密码。用用户指定密码回读验证，不写命令行、日志、预设或回执。 | engine_password_transport.rs，check-create-encrypted-gui.py，encrypted_split_selection.rs | PASS [普通范围](ab-workbench-15.md#普通范围验收) |
| C07 | 时间信息与来源访问时间 | 修改、创建和访问时间各有默认/保存/不保存，压缩包时间默认或取最新。来源访问时间保护单独控制，保护失败有提示且不损害原件。 | input-atime.js，compression_times.rs，check-create-timestamps-gui.py，check-create-preserve-gui.py | PARTIAL |
| C08 | 压缩预设 | 新增、套用、同名替换、换格式确认和删除。旧 levelVersion 的最高级别映射正常。仅存格式、方法、级别和高级参数，不保存来源、路径及密码。 | app.js 1320–1338、2770–2841，compression-form.cjs，compression-parameters.cjs | PASS [0.20 归档创建复核](v0.20-validation.md#归档创建复核) |
| C09 | 创建后检查和多输出 | 默认检查完整性，区分创建失败、检查失败和取消检查。逐项显示输出及是否验证，支持结果分页、重试、重载草稿、复查、打开输出与所在位置。旧版“复制文件”作用于当前结果行，分卷须按该包的完整输出清单处理。中断后核对已形成的输出和原件。 | app.js 1698–1868，compression-jobs.cjs，verified_zip_create.rs，verified_7z_create.rs | PARTIAL |

### E · 提取、冲突及原件保护

| ID | 基线入口 | 需观察的原生验收结果 | 基线证据 | 状态 |
| --- | --- | --- | --- | --- |
| E01 | 分裂按钮、普通解压、智能解压 | 主按钮根据选区、当前目录、搜索、编号、深度及回收方式更新。选区、当前目录、整包范围可切换。智能目录不多包一层，单文件、同名顶层目录和复合扩展名预测与实际路径完全一致。 | app.js 2962–3162、3927–3946，smart_extract.rs，check-smart-extraction-gui.py [普通解压](extraction-location.md) | PASS [普通范围](ab-workbench-21.md#普通范围验收) |
| E02 | 目标和完成选项 | 输入、原包目录、系统选择器、桌面/文档/图片/下载、子目录和上一级。预测输出路径可复制。完成后打开、完成后关闭、记住选项按本次决定执行，目录仅会话内沿用。失败、部分结果和待处理任务不能触发错误退出。 | app.js 3162–3321、4268–4308，task-output.cjs [目录和偏好](extraction-location.md) | PARTIAL |
| E03 | 冲突预览与替换授权 | 停止、跳过、改名、替换四种决策。预览成员与现有目标大小、时间、父路径阻挡和目录冲突，分页可看全。最终提交复验版本，路径、范围、选项或目标改变时旧授权失效。替换只限本次，旧配置中 overwrite 回退到停止。 | operation-preview.js，operation-preview.cjs，check-same-session-overwrite.py，check-selected-extract-conflicts.py | PASS [普通范围](ab-workbench-15.md#普通范围验收) |
| E04 | 选中解压与完整性证明 | 空选区不能扩大为全部。重复成员、同名路径冲突走编号保留，禁止危险编辑和回收。未选块损坏不能静默成功。校验复用由引擎的持有证明决定，关闭、变更、取消及失效时撤销。 | verification.rs，verification-close.cjs，check-ordinary-selection.py，check-selected-zip-cache.ps1 | PASS [普通范围](ab-workbench-15.md#普通范围验收) |
| E05 | 重试与结果 | 记录已写入、跳过、重命名和部分成功，区分未确认数目。保留原包、选区和编码，支持换目标、处理冲突、输入密码和补卷重查。精确重试跳过项，未知部分结果不推断为安全完整。 | app.js 3322–3389，extract-password.cjs，task-output.cjs，check-daily-desktop.py | PASS [普通范围](ab-workbench-15.md#普通范围验收) |
| E06 | 完整性检查与自动回收 | 只按用户明确选择回收，整包、单卷、支持格式、非跳过、无活动子包、完整清单以及已验证文件数均为必要条件。取消或证据不足保留源，回收失败与解压结果单列。进入不可取消阶段前复核。系统回收实测需隔离。 | jobs.rs，verification.rs，check-hosted-recycle.py [原包保护](recycle.md) | PARTIAL |
| E07 | 手动回收 | 显示原包与影响范围，再确认。仅处理审阅过且未变化的原件。禁止同名换包、分卷或嵌套误回收。成功后同步最近记录和标签。仅在隔离环境核实回收与还原哈希。 | desktop.rs，nested.rs，app.js 4589–4623，check-hosted-recycle.py [原包保护](recycle.md) | PARTIAL |

### D · 深度与批量作业

[批量窗口测试报告](batch.md)记录 x64 Debug 下 24 项定向测试和 9 组真实窗口场景。D02、D03 已核对累计文件数暂停、自选恢复位置、按节点提升限制及继续、切换成员清空已知密码、跳过与结束保留。D04、D05 以普通临时文件核对迟到同名、失败与跳过项重试、完成当前项后停止、异常退出、任务页恢复和损坏记录备份。受控中断的进程组退出码 79 单列，随后正常重启核对只处理未开始项。D06 观察活动会话入口、多选确认、返回、刷新撤销旧授权及重启后禁用过期会话。ab6 的 `batch-ab6`、`batch-ab6-deep` 和 `batch-ab6-resume` 通过 13/13 组，共 17 次常规启动、60 张截图。新增 D01 四类应用容器字节保持、D02 预留空间保护、D03 保存失败后移开普通占位文件再保存、D04 取消并放弃续跑。ab6 中已保存零项时的提示错误已由 2dd97ed 修复，[复测零项与已保存一项](batch.md#深度解压保存失败回执复测)。真实低磁盘、权限拒绝、跨进程竞争与系统回收未核销。

| ID | 基线入口 | 需观察的原生验收结果 | 基线证据 | 状态 |
| --- | --- | --- | --- | --- |
| D01 | 单包及批量深度解压 | 浏览、投递、粘贴、去重、移除和预计目录。按内容递归识别归档并合并卷组，Office、APK、JAR、EPUB 保持完整。独立输出目录遇同名另编号，明示保留初始包与回收的区别。 | deep-extract.js，deep-extract.cjs，deep_extract.rs，deep_volume_plan.rs | PARTIAL |
| D02 | 限制与恢复位置 | 默认 8 层、256 包、10 万文件、20 GiB 解码、预留 1 GiB。允许调整，原包计首层，重试也累计。超限、磁盘不足和无权写入从当前点暂停，已验证结果及其所在路径可追溯。 | deep-extract.js，deep_extract_plan.rs，deep_publication_state.rs | PARTIAL |
| D03 | 待处理节点、重新保存、结束会话 | 区分每层密码、冲突和发布失败，显示路径与原因。节点重试、跳过、调整限制、恢复保存或结束。显示保留原包、子包、同名文件、输出数量、最大深度和恢复目录，过期会话不能复用。 | deep-extract.js，deep_extract.rs，check-quick-extraction.py | PARTIAL |
| D04 | 批量检查完整性与普通解压 | 预览每包目标和冲突，批量授权前重新确认。停止当前项并保留未开始项。成功、部分、跳过、失败、待确认、取消、中断各自汇总，支持仅重试失败或跳过项。 | app.js 839–1301，batch-outcome.cjs，check-batch-extract-desktop.py | PASS [普通范围](ab-workbench-14.md#普通范围验收) |
| D05 | 续跑、异常退出 | 逐包登记，退出保存。恢复时显示可能已落盘的中断项，只显式继续未开始项，重核当前路径和目标。保留可选择备份的损坏记录，防止重复认领和并发覆盖。 | batch_resume.rs，batch_resume/journal.rs，check-batch-resume-desktop.py，check-batch-crash-desktop.py | PASS [普通范围](ab-workbench-14.md#普通范围验收) |
| D06 | 恢复目录管理 | 显示可回收范围，任何忙碌或活动会话均不能清理。路径、标记和文件再次核对，明确选择后才能回收。晚到的结果不能覆盖用户输入。真正回收需隔离。 | archive-recovery.js，deep_extract.rs，check-recovery-desktop.py | PARTIAL |

### J · 任务、并发与退出

| ID | 基线入口 | 需观察的原生验收结果 | 基线证据 | 状态 |
| --- | --- | --- | --- | --- |
| J01 | 后台任务与历史 | 区分准备、执行、检查、发布、回收等阶段，进度未知时不伪造百分比。展示当前项、时间、阶段工作量、错误详情、目标路径、原件状态、定位、重试和关闭。可展开、收起、选择任务、复制详情，状态更新不夺焦点。 | progress.js，progress-focus.cjs，task-output.cjs，app.js 564–835、4648–4689 | PARTIAL |
| J02 | 任务生命周期 | 单独的启动、进度等待、完成通知、取消、取结果和释放。完成发生在等待之前也不丢通知。清单单独接收并避免多次序列化。拒绝丢失的任务和重复消费。异常不留假成功。 | jobs.rs，archive-listing.js，[check-desktop-job-units.ps1](https://github.com/qing-yi-5427/qing-zip/blob/v0.18.0/scripts/check-desktop-job-units.ps1) | PASS [结果接收与释放](before-ab12.md#结果取消与重试) |
| J03 | 两个解压加一个列表 | 两个标签可同时向独立目录解压，期间可开第三列表。切换与取消仅影响所选任务。同源、祖先目录、输入输出交叉及深度编号邻居要阻止。布局不确定或续跑独占，不能开放第三个解压。 | jobs/slots.rs，parallel-extraction.cjs，secondary-listing.cjs，check-parallel-extraction.py | PASS [并行任务与取消](before-ab12.md#结果取消与重试) |
| J04 | 关闭窗口或退出 | 有工作、批量续跑、未保存内层、外部编辑会话时先给出对应选择。继续运行、取消并等安全结束、返回编辑、确认丢弃均能恢复。清理空闲会话和验证句柄，检查进程树和临时文件。 | app.rs 192–210、343–362，nested.rs，verification-close.cjs | PASS [普通范围](ab-workbench-15.md#普通范围验收) |

### M · 包内变更、维护与恢复

| ID | 基线入口 | 需观察的原生验收结果 | 基线证据 | 状态 |
| --- | --- | --- | --- | --- |
| M01 | 添加、粘贴或拖入现有归档 | 显示目标包和包内目录，列出来源重名及已有匹配。新写内容的密码、算法与原包兼容，不悄悄解密原条目。支持保留访问时间，失败或取消后保留草稿、焦点和原件。 | app.js 3423–3581，archive_add.rs，check-zip-append-desktop.py，check-add-preserve-gui.py，[窗口复核](save-as.md) | PARTIAL |
| M02 | 更新、仅更新、同步 | 支持添加替换、较新或同时间不同大小更新、只更新已有、同步范围。同步的删除列表要预览、明确核对、携带审阅版本。输入、模式、密码、来源或归档改变后重审。 | operation-preview.js，operation-preview.cjs，update_modes_tests.rs，check-archive-edit-contention.py，[窗口复核](save-as.md) | PASS [普通范围](ab-workbench-20.md#普通范围验收) |
| M03 | 重命名、删除和 ZIP 注释 | 校验选择和版本，删除前列出影响的目录与文件，当前页及祖先重新加载。支持读取修改注释，读写保持原编码与元数据。只读、多卷、旧清单或不可信输入不放行危险编辑。 | edit_members.rs，archive_comment.rs，reviewed_operations.rs，archive-maintenance.cjs，[窗口复核](save-as.md) | PASS [普通范围](ab-workbench-21.md#普通范围验收) |
| M04 | 中断写回与另存为 | 临时构建、验证和提交保留可恢复状态。原包被替换、同路径争用、验证失败、强制退出后再次打开，逐一核实原件与候选。用户另存不得覆盖已有路径。 | edit_recovery.rs，owned_update.rs，check-interrupted-archive-update.py，check-ordinary-commit-recovery.py，[窗口复核](save-as.md) | PARTIAL |
| M05 | 修复 ZIP/ZIPX 与选取救援 | 对损坏包仅恢复可验证项目到新文件，列出跳过与部分恢复原因。选区校验失败后提供单独的救援路径，不能把选择性取回当全包完好，不改原件。 | archive-recovery.js，repair_integration.rs，check-zip-recovery.py | PASS [普通范围](ab-workbench-17.md#普通范围验收) |
| M06 | RAR 恢复与补卷 | 从 RAR、REV 或首卷问题进入，使用恢复记录或同目录恢复卷，必要时输入已知密码。新目录建议不覆盖用户编辑。收据区分已恢复与未恢复并可打开结果，原件哈希不变。 | rar_repair.rs，rar_family.rs，check-rar-recovery.py | PARTIAL |
| M07 | 只读包解压后重新打包 | 仅在非内层、无歧义、版本有效且不支持编辑时提供。用全新目录完整提取，取消、跳过、部分输出不得自动进入创建。新包、原包与解出目录都保留。 | archive-recovery.js，archive-maintenance.cjs，check-recovery-desktop.py | PASS [普通范围](ab-workbench-13.md#普通范围验收) |

### N · 嵌套归档与外部编辑

| ID | 基线入口 | 需观察的原生验收结果 | 基线证据 | 状态 |
| --- | --- | --- | --- | --- |
| N01 | 双击内包或作为压缩包打开 | 已打开的同一父子项复用标签，分层密码不混用。内层临时路径不出现在最近列表。父链、成员和原包可追溯，打开失败释放会话。 | app.js 5421–5428，nested.rs，nested-tabs.cjs | PASS [普通范围](ab-workbench-20.md#普通范围验收) |
| N02 | 内层编辑与逐层写回 | 改动标识、保存到外层、祖先重新载入。内部成功但外层冲突时提示真实结果并保留可恢复副本。深层关闭、关闭其余、退出按父子关系处理，确认保存/丢弃/返回。 | app.js 5429–5460，check-nested-multi-layer.py，nested_multi_layer_recovery.py，nested_save_capacity.py | PASS [普通范围](ab-workbench-16.md#普通范围验收) |
| N03 | 外部编辑会话 | 明确选中单文件，默认记事本或用户选择的编辑器。编辑进程仍运行、转交另一窗口、退出三态分开。检查已保存内容、另存、确认写回、结束不写回，切换多个会话不能混淆。仅用受控测试编辑器。 | editor_process.rs，app.js 5528–5572，qzip-gui/tests/fixtures/editor.rs，[窗口复核](save-as.md) | PASS [普通范围](ab-workbench-16.md#普通范围验收) |
| N04 | 保留编辑副本 | 结束时说明工作副本的状态，之后编辑不悄悄写回。重启后按包名和成员找回并另存，源被替换或选择过期时拒绝。失败不得丢失工作副本。 | edit_copies.rs，app.js 5573–5606，nested_restart_gui.py，[窗口复核](save-as.md) | PASS [普通范围](ab-workbench-16.md#普通范围验收) |

### P · 预览、密码本和隐私

| ID | 基线入口 | 需观察的原生验收结果 | 基线证据 | 状态 |
| --- | --- | --- | --- | --- |
| P01 | 文本预览 | 自动检测、UTF-8、GBK、UTF-16 LE/BE、Windows-1252，无效编码、超限、二进制及无支持类型有明确反馈。切换编码、关闭和换包后不串内容。可解压当前文件。 | app.js 3408–3422、4971，preview.rs | PASS [普通范围](ab-workbench-13.md#普通范围验收) |
| P02 | 图片、缩略图、原图 | 归档维护按当前目录优先列图片，其余随后。可见项分批取缩略图，图片解码和内存有上限，原图交给查看器前核实内容及来源。最小化、切标签和关闭释放缓存。涉及外部查看器与来源标记在隔离环境验证。 | preview.rs，preview/，app.js 5011–5122，compare-slim-desktop.py | PARTIAL |
| P03 | 缓存与策略 | 旧文本读取上限 2 MiB，图片 32 MiB，解码像素预算 192 MiB，预览缓存 64 MiB/最小化 4 MiB。前端缩略图最多 96 项或 12 MiB。核对修改归档、密码或策略变化后无旧内容，任务停止无迟到弹窗。 | preview.rs，machine_policy.rs，check-archive-memory.py | PASS [普通范围](ab-workbench-21.md#普通范围验收) |
| P04 | 密码本及已知密码输入 | 添加、备注、遮罩、显示、选择、删除和确认。自动使用已保存密码与成功后自动保存分开。只有经验证成功并实际使用的解压密码可按选择保存，取消、失败或未使用不存。只用虚构的已知凭据和独立 DPAPI 数据。 | password-book.js，password_book.rs，password-book.cjs，check-password-retry-gui.py | PARTIAL |
| P05 | 密码错误与重试 | 按外层、内层、头加密、仅选中加密项、文本预览和普通解压显示相应输入。错误时不复用错误值，关闭标签释放密码。配置、命令行、诊断、截图和预设不暴露明文。 | extract-password.cjs，engine_password_transport.rs，zpaq_password_transport.rs | PARTIAL |
| P06 | 旧版口令猜测入口 | 仅标记历史差异。此功能涉及尝试绕过密码保护，不实施、不测试，不把密码本和正常解密计为该项通过。 | 旧版工具目录 | BLOCKED |

### T · 工具、设置、窗口及系统集成

| ID | 基线入口 | 需观察的原生验收结果 | 基线证据 | 状态 |
| --- | --- | --- | --- | --- |
| T01 | 工具箱和当前归档工具 | 分类、别名、空格多词、SHA- 前缀、无结果、清空和分卷捷径。当前包直接带入路径、编码和可用成员，返回正确页与焦点。运行中可取消并等待结束，防止误切目标。 | tools.js，app.js 4163–4263、4690–4806，toolbox-search.cjs，tool-cancellation.cjs，archive-maintenance.cjs | PASS [普通范围](ab-workbench-21.md#普通范围验收) |
| T02 | 文件或目录校验 | 枚举可用算法、常用组合和多选。单个值、带标签及常见清单行比对，区分值相同但文件名不同。显示递归结果及空目录，支持单项或全部复制。 | checksum-view.js，checksum-folder.cjs，checksum-results.cjs，checksum_files.rs，check-recursive-checksum-gui.py | PASS [校验值实测](fields.md#t02-校验值) |
| T03 | SHA-256 清单 | 选择清单及核对目录，统计一致、不一致、缺失、不可读、行无效，支持只看问题。拒绝越界路径，不把无法读取当作一致。 | checksum/manifest.rs，checksum-view.js，checksum-results.cjs | PASS [AB9 及 0.20](checksum-parts.md) |
| T04 | 分割与合并 | 支持字节、KiB、MiB、GiB，保留源和独立 .parts 目录。合并从 .001 开始，可指定总字节数；有清单验证每块与整体 SHA-256，无清单明确末卷限制。核实缺卷、损坏和取消。 | tools.js，engine/file_parts.rs，operations_integration.rs | PASS [AB9 及 0.20](checksum-parts.md) |
| T05 | 引擎能力和 LZMA 基准 | 显示实际读写格式、引擎缺失和限制。线程 1–256、字典选择、1–20 轮、取消、耗时、压缩/解压指标及原始报告。不能把内部算法基准充作日常吞吐量。 | tools.html，tools.js，engine/benchmark.rs | PASS [普通范围](ab-workbench-21.md#普通范围验收) |
| T06 | 帮助、关于和手动更新 | 显示版本、许可、官网和帮助。只在手动操作发起检查。离线、超时、限流回退、重复点击、关闭后返回、同版/新版/本地较新、预发布处理及文字化说明。仅打开核定网页，不自动下载安装。 | updates.rs，app.js 4807–4866，update-check.cjs | PARTIAL |
| S01 | 外观与窗口状态 | 系统/浅/深主题、舒适/紧凑、材质偏好或可用性回退。高对比度、减少动态效果、不同 DPI、跨横竖屏、最小化、最大化、还原、贴靠、窗口拖动、关闭。原主窗 1120×820、最小 780×620 逻辑像素用作对照。 | appearance.js，appearance.cjs，motion.js，motion.cjs，window_snap.rs，tauri.conf.json，[窗口复核](save-as.md)，[对比度、四窗联动与恢复](design-review.md)，[最小化后唤醒](../../scripts/native-bench/workbench_frame_wake.py) | PARTIAL |
| S02 | 主菜单、行菜单和焦点 | 禁用项、子菜单、窄窗退回、边缘翻转、悬停容错、单选/勾选和快捷键提示。全部操作键盘可达，焦点可见且弹窗关闭时回到触发控件。检查 UI Automation 名称、角色、状态、选中和进度。 | command-menu.js，command-menu.cjs，check-command-menu.py，native_menu_accessibility.py | PARTIAL |
| S03 | 旧配置导入、保存和隐私 | 仅用自制旧版数据逐项核下表。读取失败、损坏、取消、并发及二次启动不会覆盖现有数据。单次替换授权、明文密码和临时工作副本不写入设置。进展见[合成配置与旧版窗口实测](upgrade.md)。 | app.js 28–47、123–129、1362–1400，password-book.js，input-atime.js [两个工作台](upgrade.md#两个工作台共享同一配置) | PARTIAL |
| S04 | 文件关联设置 | 读取当前状态、常用格式选择、草稿、撤销、保存、修复、刷新和打开 Windows 默认应用设置。尊重已有 UserChoice 及扩展名默认值。冲突时回滚，仅注销本实例拥有的项目。仅在隔离环境核对真实候选及注册表前后值。 | associations.rs，associations/open_with.rs，association-draft.cjs，check-hosted-explorer.py，[格式图标与集成归属](format-associations.md) | PARTIAL |
| S05 | 文件、目录、混选压缩菜单 | 文件与目录开关各自保留。单文件、多文件、目录、两种混选顺序、超限和多组转发分别验证。路径空格、中文、引号边界和初始化竞争不丢项，不误拆任务。真实 Explorer 注册和调用需隔离。 | shell_compress.rs，file_menu.rs，folder_menu.rs，qing-shell，check_classic_shell.py，check-hosted-explorer.py | PARTIAL |
| S06 | 右键快速解压与队列 | 普通、智能、快速及保留初始包的不同入口。相同请求去重，保留策略优先。处理密码、冲突、暂停、继续、跳过、清空、失败和中断后禁止误关。快速路径能独立运行，启动不初始化完整工作台。 | instance.rs，quick_menu.rs，app.js 5248–5420，shell-queue.cjs，check-quick-extraction.py，[窗口复核](save-as.md) | PARTIAL |
| S07 | 安装、升级、卸载 | 测试快捷方式归属、同目录旧文件、旧菜单、打开方式、卸载后保留用户数据和第三方文件。检查取消、失败、恢复以及禁用菜单在升级后仍禁用。仅在获准一次性环境进行真实安装。 | installer.nsi，associations/shortcuts.rs，retired_install.rs，check-nsis-retired-hosted.py，check-nsis-upgrade-hosted.py，[构建及模拟边界](packaging.md)，[从 0.18 升级与 0.20 同号换版](upgrade-rehearsal.md) | PARTIAL |

### L · 源码保留的本地和双栏能力

| ID | 基线入口 | 需观察的原生验收结果 | 基线证据 | 状态 |
| --- | --- | --- | --- | --- |
| L01 | 双栏本地目录和归档目录 | 切换左右栏、输入路径、上下级、前后历史、懒加载目录树、分页、选择、焦点和键盘。每栏保留各自状态，后台暂停探测，返回检查变更，迟到结果不覆盖新位置。 | file-workspace.js，file-workspace.cjs，workspace-tree.cjs，workspace-keyboard.cjs，workspace-notify.cjs | PARTIAL |
| L02 | 新建和双栏传送 | 新建文件/文件夹，本地复制移动、本地到归档加入或移动、归档到本地导出、归档间复制。两端校验审阅版本及冲突，不允许包内来源直接移动。未确认删除时保留源并给出部分结果。涉及事务或特殊边界仅在隔离环境实测。 | archive_move.rs，archive_export.rs，workspace-create.cjs，workspace-preserve.cjs，check-local-navigation-gui.py [替换前复核](workspace-review.md) | PARTIAL |
| L03 | 链接与特殊文件 | 链接创建、检查、目标编辑和清除前验证文件身份及收据。链接不当目录遍历，硬链、符号链接、目录连接、WSL 和权限失败分类。仅在获准隔离环境实测。 | file_workspace_links.rs，workspace-links.cjs，check-local-links-gui.py | NOT RUN |
| L04 | 附加数据流与受保护属性 | 只在获准隔离环境做清单、选择与另存，复核流版本、大小和异常后输出。EFS、EA、稀疏、压缩、来源标记、事务和特殊文件系统边界不在工作主机测试。 | file-streams.cjs，workspace-stream-export.cjs，motw_propagation.rs，check-stream-export-gui.py | NOT RUN |

### Q · 引擎、公平对照与交付验证

| ID | 基线入口 | 需观察的原生验收结果 | 基线证据 | 状态 |
| --- | --- | --- | --- | --- |
| Q01 | 已支持格式与 CLI | 记录能力列表，按不同路径复核 ZIP/ZIP64/ZIPX、7z、RAR、TAR 与压缩 TAR、分卷、加密、安装包、旧格式、流、磁盘映像和特殊容器。保留 CLI、worker 的退出码、标准输入输出、参数与版本兼容。 | engine_integration.rs，operations_integration.rs，installer.rs，korean.rs，legacy_expansion.rs，legacy_integration.rs，rare_formats.rs，raw_streams.rs，stream_formats_integration.rs，envelopes.rs | PARTIAL |
| Q02 | 文件安全、完整性和失败恢复 | 普通样本完整解出并逐字节比较，恶意路径拒绝、引擎超限、错误密码、磁盘空间、临时区、受控 worker 生命周期、部分发布、取消及中断可追溯，不降低校验。特殊边界在隔离环境单独验证。 | engine_staging.rs，native_hardening.rs，regressions.rs，direct_extraction.rs，extraction_threads.rs，check-ordinary-commit-recovery.py，check-zip-throughput.py | PARTIAL |
| Q03 | 实机性能 | 同设备、输入、启动次序轮换、Release 基线和候选。区分冷缓存、首次配置和热启动，记录整棵进程树 CPU/GPU、内存、首窗和内容、十万行滚动/搜索/排序、缩放、切页、弹窗、后台、右键、吞吐及异常帧。见 baseline.md 的口径。 | scripts/native-bench/，compare-common-extraction.py，measure-webview-archive.py，[资源](ab25-classic-performance.md)，[交互](ab25-interaction.md) | PARTIAL |
| Q04 | 视觉与交互 | 同场景截图及必要录像，明暗主题、不同缩放和实际刷新率，追踪中文输入法合成、键盘焦点、无障碍工具、窗口边界、动态效果与任务期间的响应。私有桌面效果不能证明显示器实际呈现。 | UI_DESIGN_SYSTEM.md，check-reviewed-desktop.py，native_display_scale.py | PARTIAL |
| Q05 | 包、源码与许可 | 便携 ZIP 及安装包校验、PE 架构和依赖、离线运行、干净环境构建、引擎来源包、修改说明、第三方授权、构建说明和可重跑回归。查看 Rust 依赖树、分发文件、真实进程及模块，排除 WebView/Tauri 和 Web 前端运行时依赖。实际安装按 S07。 | verify-runtime.py，check-public-package.py，package-engine-sources.py，modified_crate_sources.py，audit_pe_security.py | PARTIAL |

## 快捷键、窗口事件与持久化

以下按 `app.js` 3909–3926、4052–4138、4501、4513–4564、4797–4805、5170–5188 和专用组件处理器整理。焦点在输入框、菜单、模态层或 IME 组合中时按上下文路由。验证快捷键是否作用于正确对象和是否误触危险动作，不能仅核对快捷键绑定。

| 焦点范围 | 旧版操作契约 |
| --- | --- |
| 全局 | Ctrl+O 打开，Ctrl+N 新建，Ctrl+E 解压，Ctrl+T 检查，Ctrl+R 刷新，Ctrl+F 搜索，Ctrl+S 写回内层，Ctrl+W/F4 关标签，Ctrl+Tab/加 Shift 循环，F1 关于，F5 设置，F7 目录树，Alt+F4 走窗口关闭流程。 |
| 包内项目 | Enter 打开，Backspace 上级，空格切换，方向/Home/End/PageUp/PageDown 导航，Ctrl 仅移焦，Shift 选区，Ctrl+Shift 叠加。Ctrl+A 全选，Ctrl+C 文件，Ctrl+Shift+C 路径，Ctrl+V 粘贴，Insert 添加，F2 改名，Delete 删除条目，Ctrl+Delete 请求回收原包，Ctrl+Shift+M 注释，Alt+Enter 属性。 |
| 选择和搜索 | 小键盘加/减按 * 或 ? 名称模式选择/取消，配 Alt 按类型操作。搜索框 Enter/向下聚焦首项，结果 Ctrl+Enter 定位，Esc 清空并还原。工具箱 Ctrl+F 全选查询，Esc 清空。 |
| 树和标签 | 树上/下/Home/End 移焦，左折叠或父级，右展开或子级，Enter 进入。标签左/右循环、Home/End 首尾、Delete 请求关闭。 |
| 菜单、表单、投递 | ContextMenu 或 Shift+F10 行菜单，方向键与 Home/End 移动，左右进入返回，Esc 返回或关闭，Tab 退出菜单或在弹窗中循环。解压主按钮 Alt+下、箭头按钮下打开选项。Ctrl+Enter 确认提取，IME 和长按不能重复提交。Esc 取消拖出准备与投递高亮。 |
| 操作系统 | 处理首实例、后续队列唤醒、关闭确认、系统主题和缩放变化、标题栏贴靠、最小化释放预览、恢复、拖放和多窗口焦点。不得重复转发同一组选择。 |

升级风险、旧目录和待验证的首启路径见[升级兼容性检查](upgrade.md)。实际安装、关联和用户数据迁移仍须单独核销。

| v0.18.0 存储项 | 兼容验收 |
| --- | --- |
| `qing-preferences` | theme、material、density、overwrite、sameFolder、openAfter、closeAfter、deepExtract、deepLimits、listStyle、iconSize。检查默认值、枚举、越界、损坏、空值和不再支持的材质回退，尤其不持久化“替换”。 |
| `qing-recent`、`qing-editor-path` | 最近列表为 JSON 数组，编辑器路径为原始文本。导入不能执行路径或触发真实文件扫描。 |
| `qing-columns`、`qing-fit-columns`、`qing-menu-layout` | 列标识、可见、宽度、顺序、适应宽度，目录树与状态栏显隐，工具栏标准/小/大/隐藏。 |
| `qing-profiles`、`qing-compression-times`、`qing-add-preserve-atime` | 格式、levelVersion、方法、参数和创建后检查。分开保存压缩包内时间与添加来源访问时间。 |
| `qing-remember-extraction-passwords`、`qing-use-saved-passwords` | 旧值为 on/off 字符串，前者默认关，后者默认开，仅测试自制已知数据。 |
| `%LOCALAPPDATA%\OpenBandiZip\passwords.dpapi` | 保持当前 Windows 用户保护、锁、记录和写回兼容，不能导出明文或将真实密码本用于测试。 |
| `%LOCALAPPDATA%\qing-zip\BatchResume`、`EditedFiles` | 核对待续跑记录、意外退出日志和编辑副本索引与文件，兼容记录版本，读取损坏时不自动清空。 |
| `%LOCALAPPDATA%\qing-zip`、`%LOCALAPPDATA%\OpenArchive\PreviewFiles` | 保留深度恢复路径和标记。预览副本只能按原规则验证、复用或清理，不能把用户同名目录当缓存。 |
| `HKCU\Software\OpenArchive\Extraction\KeepInitialArchive` | 一键及深度保留初始包，与一次性的普通解压选择分离。开关与实际菜单命令一致，配置异常优先保留源。 |
| `HKCU\Software\Classes`、`Software\OpenArchive\Capabilities`、`Software\OpenArchive\Associations` | 仅在隔离环境验证安装路径和所有权变化。文件、目录、混选、快速菜单、打开方式和默认应用分别核对。不写用户 UserChoice。 |

### 命令行和资源管理器

`instance.rs` 接受无开关路径、`--compress-folder`、`--compress-files`、`--selection-limit`、`--smart-extract`、`--extract-here`、`--quick-extract`、`--quick-extract-keep`。`shell_compress.rs` 另有文件和文件夹 COM 服务入口。核实长路径上限、无效选择原子拒绝和多组参数边界。保留 `qing-shell/tests` 的 `args.cpp`、`argv-fixture.cpp`、`classic-menu-forwarding.cpp`、`com.cpp`、`selection.cpp`。

安装生命周期另验 `--install-open-with`、`--upgrade-folder-menu`、`--unregister-folder-menu`、`--register-compression-menus`、`--unregister-compress-menu`、`--register-quick-menu`、`--unregister-quick-menu`、`--unregister-owned-associations`、`--install-owned-shortcut`、`--uninstall-owned-shortcuts`、`--review-retired-install-files`，以及 `--shell-compress-server`、`--shell-compress-folder-server`。上述开关不能影响本机安装，不能借测量改变注册。

原生安装包单独核对 `--register-open-menu`、`--unregister-open-menu`。检查本程序、其他安装目录、第三方接管、菜单已不存在、登记字段不一致和卸载重试。已通过 NSIS 宏展开命令核对，实际系统登记行为仍待获准的可丢弃环境验证。

## 旧版 97 项命令对照

`app.rs` 的 `generate_handler!` 为基准。按命令叶名列出一次主要归属。没有要求保留 IPC、HTML 或原命令分发方式。8 项没有找到同名 JS 字符串引用，其中 `probe_local_directory` 在双栏代码有间接依赖，`operation_status` 属进度快照。其余旧快捷函数用对应用户路径验证，避免把历史桥接函数数目当作实际能力数。

<!-- command-map -->
| 验收 ID | 基线命令 | 核对范围 |
| --- | --- | --- |
| I01、I02 | `pick_files` `pick_home_files` `inspect_home_archive` `source_kinds` | 打开及混合来源识别 |
| I03、I04 | `dropped` `startup_path` `canonical_archive_path` `take_pending_archives` | 投递、规范化与排空 |
| I05、B07 | `start_queued_archive_listing` `open_archive` `take_archive_listing` | 首包、清单身份、取回列表 |
| B08 | `preview_archive_names` | 编码预览 |
| B10 | `start_drag_preparation` `cancel_drag_preparation` `finish_drag` `discard_drag` | 拖放生命周期 |
| B10 | `copy_archive` `save_archive_as` `pick_copy_save` `reveal_path` | 复制、另存与定位 |
| B10、C01 | `clipboard_paths` `clipboard_directory` `discard_clipboard_export` `publish_clipboard_export` | 剪贴板及临时导出 |
| C01、C02 | `pick_files_for_zip` `pick_save` `pick_archive_save` `plan_compression_outputs` | 选择来源与确认输出 |
| C03、E01 | `create_zip` `extract_archive` `project_extraction` | 旧创建与提取捷径、投影 |
| E02 | `pick_folder` `known_folders` `list_directory` | 目录选择与常用位置 |
| E03、M02 | `preview_extract_conflicts` `preview_sync_deletions` | 冲突、删除预览和重新确认 |
| E04、E07 | `revoke_archive_verification` `recycle_paths` | 撤销及审阅后回收 |
| D05 | `set_batch_resume_running` `begin_batch_resume_run` `admit_batch_archive` `load_batch_resume` `backup_damaged_batch_resume` `save_batch_resume` `take_batch_resume` | 批量准入、日志和续跑 |
| D06、M06 | `recovery_folders` `recycle_recovery_folders` `suggest_recovery_folder` | 恢复目录生命周期 |
| J02 | `start_operation` `operation_status` `wait_operation` `cancel_operation` `forget_operation` | 引擎请求和后台任务 |
| J04、S01 | `cancel_and_close` `window_action` `window_maximized` `set_snap_button_bounds` `set_appearance` | 系统窗口与退出 |
| N01、N02 | `nested_sessions` `close_nested` | 内层会话 |
| N03、N04 | `external_edits` `inspect_external_edit` `finish_external_edit` `pick_editor` `retained_edits` `save_retained_edit` | 外部编辑与副本 |
| P01、P02、P03 | `preview_policy_token` `preview_entry` `preview_thumbnails` `open_archive_image` `clear_preview_cache` | 预览、缩略图与清理 |
| P04 | `password_book_list` `password_book_get` `password_book_save` `password_book_delete` | 已知密码管理 |
| T01、T02、T04 | `open_tools` `checksum_algorithms` `pick_combined_save` | 工具窗口、算法与合并 |
| T06 | `app_version` `current_executable` `check_for_updates` `open_update_page` | 应用身份和更新 |
| S04 | `association_status` `set_file_associations` `open_default_apps` | 关联查询、更改、默认应用 |
| S05 | `folder_menu_enabled` `set_folder_menu` `file_compression_menu_enabled` `set_file_compression_menu` `take_pending_folders` `take_pending_compression_files` | 文件及文件夹压缩 |
| S06 | `quick_extraction_settings` `set_quick_extraction` `take_pending_shell_extractions` | 快速菜单与解压队列 |
| L01、L04 | `browse_local` `probe_local_directory` `local_streams` | 本地目录及流清单 |
<!-- /command-map -->

## 验证来源和局限

[第 25 轮](ab-workbench-25.md)按原清单复测，增加正常恢复、最小化直接最大化、重复最小化通知和静置后键入预览四项。恢复时同时比对截图和辅助功能行位置。S07 新增两份同为 0.20.0 的安装介质演练。两项仍为 PARTIAL，系统输入、真实安装和系统登记等范围见[验收边界](ab25-remaining.md)。

- 固定 Git 树内 `obz-gui/src` 为 35 个 Rust 文件、140 个 `#[test]` 属性，`obz-rs/src` 119 个文件、674 个属性，`obz-rs/tests` 33 个文件、225 个属性。属性数只作范围索引，包含条件编译与环境限定项。`obz-gui/tests/desktop.rs` 另有桌面集成入口。51 个 `.cjs` 文件提供旧交互契约，不能在 GPUI 上原样执行。
- `scripts` 有 121 个 Python 文件、18 个 PowerShell 文件，混有辅助模块、历史对比、托管机专用、ARM64 和当前系统不宜直接执行的项目。`.github/workflows` 共 15 份 YAML。自动验收需要拆分普通样本、需隔离验证及需要真实前台的场景。旧 WebView 选择器不能作为新版验收依据。
- `start_operation` 还会按类型进入 `qzip-rs/src/operations.rs`，并由 `jobs.rs` 分流嵌套、外部编辑和深度操作。核销依据是入口可达、请求与用户意图一致、实际文件和可恢复状态正确。清单的绿色检查只验证覆盖索引，未验证这些运行条件。

# 从 0.18.0 升级的兼容性检查

对照旧版 `e3aa609` 与原生源码 `2255140`、`9d2be3c` 和 `592a877`。以下是源码审查、发行物清单核对和自制资料测试。没有把既有安装或用户资料作为样本，也没有安装、升级、卸载或回收任何文件。`QING_ZIP_ISOLATED=1` 禁止系统集成。`592a877` 加入专用测试例外，只有临时根目录含 `.qing-bench` 标识且 LOCALAPPDATA 和 TEMP 分别指向其中的 local 和 temp 时，隔离进程才允许在这个根目录内导入旧偏好。常规窗口基准无配套旧资料，不能代替迁移测试。

### 已复核的局部证据

`evidence/profile-02.log` 的 SHA-256 为 `74c88563dcaf88fbd143ffeeb84773fb2a37e20f9048d84ab5247daa56dcbef4`。原生库 61 项和应用 18 项全部通过。其中 4 项直接覆盖旧设置导入，另 1 项覆盖新设置的敏感字段过滤和损坏处置。

- `9d2be3c` 的 `native/src/preferences/legacy/tests.rs` 在合成的临时 LevelDB 中验证首次只读启动与工作台取得相同值，只有后者能保存原生配置。对照原库文件数和全部文件内容，均未改变。
- 临时用例还验证只取单个站点来源、Unicode、无效编码和缺失 CURRENT 的不完整数据库。读取异常时 `Store.loaded` 为假，保存请求不落盘。`native/src/app/startup.rs` 会取消这种情况下的原包回收。测试未触及真实回收站。
- `2255140` 的 `obz-gui/src/associations/quick_menu.rs` 将缺失、空、损坏或注册表类型不同的值统一视作保留。独立回执 `evidence/quick-verb-choice.log` 记录 1 项通过、158 项未选择，SHA-256 为 `0f232c5e3a0bfc818aef5fc62696de6bcb43c79732ca804e17369976e582b43c`。只测试值判断逻辑。

### 旧版发行程序写出的真实临时配置

`scripts/native-bench/workbench_upgrade.py` 驱动 0.18.0 x64 Release 写入深色与“跳过已有文件”。旧窗口加载的是独立 WebView2 资料，站点为 `http://tauri.localhost`。设置页面的事件处理程序写出偏好，退出后将测试库复制到本次隔离根目录内的旧布局。两个原生入口均使用 x64 **Debug** 程序。没有在资源管理器中注册或触发菜单。

| 输入或回执 | SHA-256 |
| --- | --- |
| 0.18.0 x64 Release 程序 | `d612aa48da5475686456d88b0f7413105e9864f73a08835574e7afffff2e300d` |
| 原生 x64 Debug 程序 | `ecad8dee138e8c80ea1fa100cafc72687d406d2d364800100905d780a3a0fdab` |
| `evidence/workbench/upgrade-003/workbench.json` | `448277e30c8a8c7464a08cc980f3eebef5f6406f0fbbc48871aa339072005ae1` |
| `evidence/workbench/upgrade-004/workbench.json` | `0dfd6fd3447230fee19310f755660fbfd786e8ccdf4c348d7777f0a1007600ed` |

两轮均先运行 `--extract-here`，工作台此前从未启动。旧配置中的“跳过”得以生效，已有同名文件保持原内容，第二项成功写出，快捷操作不创建设置文件。首次打开工作台后，深色、跳过策略及旧记录中的深度限制各字段与保存值一致。对照源归档字节和旧测试库全部文件摘要，均保持一致。六个主进程正常退出，等待期结束后各自 Job 均无残留进程。

`upgrade-004` 另从结果页进入“仅重试已跳过的项目”，确认窗显示 1 项和保留原包。确认后新增一个不同名称的文件，内容与归档内冲突项一致。已有第二项修改时间保持原值。单凭修改时间不能排除以原时间重写，后续 Release 还应核对文件身份、创建时间和内容。已复核两轮六张原生 PNG 与回执所列摘要，人工检视 `upgrade-004/migration` 下五张图。旧版原图 `01-original.png` 摘要为 `b555261c26af33d1fa13b836b57a75232591c33d3cfbbf231b6d9d630b3e5941`。图中出现本机临时路径，仅供本地验收。

界面待复核事项包括结果页重复显示同名冲突条目、正常跳过时出现修复 ZIP 入口及只有一行内容的确认窗口留白过多。不能把这两轮局部结果外推到全部 11 项偏好、已安装版本的系统集成和正式候选。

## 发布前优先试验

| 优先级 | 疑点及复现前提 | 接受标准与现状 |
| --- | --- | --- |
| P0 | 第一次使用新版就从旧快捷菜单解压，尚无原生配置。旧配置含更小的深度上限、跳过冲突或关窗偏好。 | `9d2be3c` 解除首启导入与可写权限之间的旧限制。已用旧窗口生成的资料验证 Debug 首次提取和工作台设置。待复测 Release、非默认深度限制实际生效、自动关闭与真实菜单启动。 |
| P0 | 快捷菜单与原包保留选项不一致，或者读取配置失败。 | 只有当前程序完整注册的回收命令与明确保存的字符串 `0` 同时存在，且设置有效、非隔离、未跳过、成功写出并复核原件后，才允许按用户选择回收。`2255140` 已将缺失和错误类型改为保留原包。仍需验证旧菜单未更新、无效配置、曾选跳过、命令转交、失败或取消时原件均留存。 |
| P0 | 部分旧配置读取失败，却被当作全新配置保存。 | `9d2be3c` 从同一内存快照读取，优先选有主偏好的单个来源。限制 4096 个文件和总量 64 MiB，核对文件标识、时间、大小及前后目录清单，发现变化或损坏时只读并提示。恶化场景如真实浏览器同时写入、压缩表损坏和异常退出仍需隔离验证。 |
| P1 | 便携版和安装版并行，或旧、新版同时运行。 | `obz-gui/src/instance/handoff.rs` 按程序映像等信息划分实例，配置和恢复索引则按当前用户共享。单进程写入队列无法证明两个目录启动时没有旧值回写。用自制配置验证交叉编辑、恢复索引、退出顺序和旧程序仍运行时的升级处理。 |
| P1 | 旧版预设、列布局和操作习惯在保存时变化。 | 对照下表做完整往返，保留合法参数。明确列出被过滤的长预设、未知字段及不可复用设置，不能把读取成功计为还原成功。 |
| P1 | 旧卸载项缺字段、用户移动目录、修改程序文件或有自放的词典与组件。 | 只识别已核对的所有权。遇到未知安装或冲突停止并给出可执行的处理说明。退出安装程序、重试、卸载、随后重装都应保留非程序文件。尚未在可丢弃环境实测。 |

## 数据去向

以下目录均相对 `%LOCALAPPDATA%`。安装文件所有权与用户资料分开。绝不能把旧目录当作安装残留整体清理。

| 数据 | 对照位置 | 验收重点 |
| --- | --- | --- |
| 旧版偏好 | `dev.openarchive.app\EBWebView\Default\Local Storage\leveldb` | `obz-gui/tauri.conf.json` 的旧标识和 WebView2 默认用户数据目录。只在新文件缺失时读取。核对 HTTP 和 HTTPS 下的 tauri.localhost 来源、Latin-1 标记 1、UTF-16LE 标记 0 及非 BMP 中文字符。只复制 CURRENT、编号清单和 log/ldb/sst 到最大 64 MiB 的内存环境。原目录前后逐文件比对。 |
| 原生设置 | `qing-zip\native\settings-v1.json` | `native/src/preferences.rs` 版本 1，文件上限 4 MiB。已存在且无法读取、损坏或未来版本时只读并提示。正常保存用同目录临时文件、同步和替换。滞后写入、退出、写入失败和更新后旧版启动需另验。 |
| 密码本 | `OpenBandiZip\passwords.dpapi` | `obz-rs/src/services.rs` 继续使用原位置与 Windows 当前用户保护。只在可丢弃测试账户创建已知记录。核对增改删、锁与损坏提示。设置、日志、截图和安装清单不应含记录内容。 |
| 批量续跑 | `qing-zip\BatchResume\pending.json` | `obz-gui/src/batch_resume.rs` 继续识别普通队列暂停 v1、执行中 v2。v3/v4 保留。智能与深度队列用 v5/v6 区分模式，不能由旧版误作普通队列。损坏、来源变化、已完成及未完成项均需单独验证。 |
| 编辑副本 | `qing-zip\EditedFiles\index.json` 及同目录副本 | `obz-gui/src/edit_copies.rs` 保留 path、parent、member 与可选 nested 证明。旧记录缺少 nested 时只按普通副本处理。核对失效外层、断电后副本、改名和多层写回。 |
| 深度恢复 | `qing-zip\DeepRecovery`、`qing-zip\DeepRecoveryIndex` 与用户指定目录 | `obz-rs/src/engine/deep_extract.rs`、`recovery_files.rs`。验证默认和自选路径，外部文件移动或记录不全时保留有效结果。 |
| 预览副本 | `OpenArchive\PreviewFiles` | `obz-gui/src/preview.rs` 按原标记和归属复核。无标记同名目录、用户自放文件、编辑恢复副本不得随升级清理。 |
| 快捷与关联 | 当前用户 `Software\OpenArchive\Extraction\KeepInitialArchive`、`Software\OpenArchive\Associations`、`Software\OpenArchive\Capabilities`、`Software\Classes` | 对照 `obz-gui/src/associations`。保留其他程序拥有的菜单、快捷方式和默认应用选择。修改后要核对命令绝对路径、标签和实际保留原件行为。 |

### 11 个本地存储键

旧前端位于 `obz-gui/frontend`。全部使用自制示例，逐键比较导入后显示、重启后行为与文件结果。

| 键 | 重点 |
| --- | --- |
| `qing-preferences` | theme、material、density、overwrite、sameFolder、openAfter、closeAfter、deepExtract、deepLimits、listStyle、iconSize。原生默认实色，图标尺寸 80–256。冲突仅持久化跳过、改名或报错。专用输出目录只对当前任务生效。 |
| `qing-recent`、`qing-editor-path` | 最近列表为 JSON 数组，规范化后最多 12 个绝对路径。编辑器为原始路径。导入本身不能执行外部程序。用不存在的普通测试路径检查提示。 |
| `qing-columns`、`qing-fit-columns`、`qing-menu-layout` | 列顺序、标识、可见性、宽度、自适应设置，树和状态栏显隐，工具栏的四种布局。分别测试缺少独立自适应键与明确开关。 |
| `qing-profiles` | 数字和字符串 level、levelVersion、format、method、分卷、线程、字典、固实、单词及创建后测试。`2255140` 过滤空名和超过 80 字符的预设，参数限指定标量，字符串上限 48 字节。核对旧合法预设不会无提示消失。 |
| `qing-compression-times`、`qing-add-preserve-atime` | 归档内部三项时间、归档时间选择、读取来源时保留访问时间分别检查。确保压缩预设和添加文件时的独立选项不混用。 |
| `qing-remember-extraction-passwords`、`qing-use-saved-passwords` | 前者按 on/off 导入，默认关闭。后者曾控制自动使用已有记录，现在 `obz-gui/src/password_book.rs` 要求明确选择。该行为变化须在迁移说明中单列，不能标作等价迁移。 |

## 发行物和升级入口

- `scripts/native-deploy/src/registration.rs` 比对已登记的安装与卸载字段。0.18.0 x64 只认可审核过的版本和安装内容，原始摘要见[打包说明](packaging.md)。已核对旧安装包和便携包的离线解包内容，不能据此证明注册表在每台设备都相同。
- 原生版本还需要 `NativePackageFiles`。程序文件允许缺失后补齐，现有同名文件内容变化应阻止覆盖。已核对的旧 DLL 与说明截图可以退役。未知词典、便携设置和普通自有文档保留。未确认的额外可加载组件阻止升级，用户可先另存或使用独立便携版。
- 未登记的便携目录、0.12.20 等更早安装和不同发行渠道没有自动接管路径。`scripts/installer.nsi` 的旧版退役分支保留给旧构建，不能外推为原生安装器也支持。验证已登记旧版、未知版本、较新版本、残留登记与根目录不匹配四种拒绝情形。
- 先核对安装文件和安装登记，另验关联、右键菜单及快捷方式。可选集成与文件替换的回退范围不同，卸载中断或可选操作失败后要核对实际文件、菜单和用户可见提示。不得对已验证目录以外的路径执行清理。

## 取证边界

安全的本机回归限于合成配置、普通临时文件与离线拆包。测试记录应包含旧版和新版摘要、用例、初始文件列表、退出状态、重启后的结果以及失败时保留的文件。完整安装、注册表、系统关联、回收站和多程序并行升级留给获准的可丢弃环境。涉及路径重定向、额外数据流、事务和特殊文件系统边界的情形只做静态审计，工作主机不得执行。

## 两个工作台共享同一配置

2026-12-29 使用独立目录、文件名不同的两份合成 ZIP 和 144 DPI 的私有 Win32 桌面。两个工作台的程序映像路径不同，SHA-256 相同，使用相同的测试配置并属于同一个受控 Job。它们分别取得不同的进程 ID 和 UI Automation 根窗口。未运行安装程序、修改关联或读取真实个人配置。

### 复现和修正

- `evidence/s03-stale-red-01.log` 在改动前复现两个模型失败。第二份工作台改变视图时会把深色主题还原为跟随系统，还会把已清空的最近记录重新写回。
- 旧行为用 **ab8 Release** 另行复现。在第一份程序切换深色并确认清空两条历史后，第二份只选择紧凑密度，磁盘变成浅色、紧凑和两条历史。见 `evidence/workbench/ab8-s03-red-workbench_settings_race/shared/case.json`。脚本在首次错误立即失败，未将该次退出算作正常退出。
- `native/src/preferences/store/merge.rs` 以当前进程成功保存的上一份快照为基准，首次取启动读到的设置。后台在同一锁下读取当前磁盘内容，只修改本次发生变化的字段。深度上限、磁盘预留和恢复目录分别比较。最近记录按打开、移除、清空的实际次序应用，重新打开同一项仍算主动操作。预设保留原先的逐个确认，创建时间偏好只在提交相应任务时更新。未改变 JSON 版本、旧版迁移、损坏配置保护和快速启动的只读设置路径。
- **Debug 6a399766** 的第一次实窗回归在重启后错误等待“浅色模式”。截图显示深色，标题栏切换按钮提示下一项“跟随系统”。修正按钮断言并增加背景像素核对，未改程序。第二轮读回深色、紧凑、0 条记录。主动再开其中一包，第一窗口再关状态栏，退出重启后只显示重新打开的包，深色、紧凑、隐藏状态栏均保留。背景采样 RGB 为 (28, 30, 35)。两个原包逐字节不变。
- 两个进程分别维护当前窗口的界面内容，不实时刷新另一窗口的选择。相同字段都已显式更改时，后提交的有效值生效。此验证针对原生程序的偏好文件，不代表不同版本的同时升级、备份恢复索引或系统集成已经通过。

### 复跑

用 `scripts/test-native.py --offline --lib preferences::store` 和 `scripts/native-bench/workbench_settings_race.py --exe <测试程序> --out <空缺的证据路径>`。临时目录内复制经过摘要核对的两个可执行副本，将第二个程序在恢复运行前加入同一 Job。仅操作自有窗口。本轮 Debug 的完整 SHA-256 为 `6a39976623391df375fe8bb94bd40fc6e29356df00cc7c9678196b4f1fec8e60`。原始失败与复测分别在 `evidence/workbench/s03-multi-01-workbench_settings_race` 和 `evidence/workbench/s03-multi-02-workbench_settings_race`，隔离单元测试 113 + 102 项及定向 Clippy 见 `evidence/s03-multi-01-{build,test,clippy}.log`。

44d559a 的配套回归还检查真实旧版生成的测试配置、辅助窗口和压缩预设及参数。`evidence/s03-multi-02-aud.log` 计入两副本场景后为 22/22 项，通过 30 次主启动、1 个额外工作台、1 次旧程序启动、97 张截图的索引与像素复核。

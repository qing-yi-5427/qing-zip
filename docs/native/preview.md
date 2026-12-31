# 工作台预览迁移与验收

基线为 0.18.0（`e3aa609c779e430669dd184e6134704f172bc8ba`）。旧入口仍可在该版本的 `obz-gui/frontend/app.js` 及 `obz-gui/src/preview.rs` 核对。下表只描述主工作台的归档成员预览。

| 清单 | 旧入口及应保留的行为 | GPUI 实现 |
| --- | --- | --- |
| P01 文本 | `app.js` 3408–3422、4964–4971。空格预览，识别扩展名和无扩展名文档。自动识别、手选编码、错误反馈、单项解压。 | `forms/maintenance/preview.rs`、`preview/text.rs` 和 `forms/layout.rs`。自动处理 UTF-8、BOM 和 GBK，手选 UTF-8、GBK、UTF-16 LE/BE 或 Windows-1252。显示检测结果和截断状态。编码或密码变化时先清空结果，再等新请求。 |
| P02 图片 | `app.js` 3408–3422、4174–4240、5011–5122。普通打开、内嵌查看、从选区或当前目录开始、可见项分批缩略图、损坏项独立报错。 | `forms/maintenance/members.rs`、`preview/sequence.rs`、`app/image.rs`、`directory/rows.rs`。空格内嵌，Enter 或双击普通图片请求默认看图程序。更多操作中的“图片预览…”优先选区里的首张可见图片，否则按当前目录优先、其余按原清单顺序。方向键与上一张、下一张循环切换，返回保留最后一张。 |
| P03 缓存与策略 | `app.js` 5011–5122、5237 及 `preview.rs`。修改原包、切换标签或修改密码后不得串用旧内容。格式策略变化后不得重用旧结果。释放已离场的纹理，最小化后削减原始缓存。 | `qzip-gui/src/preview/reviewed.rs`、`app/image/cache.rs` 与 `preview/lifecycle.rs`。请求携带已浏览版本和缓存代次，工作线程按原包及分卷核对输入，并在命中缓存时重新验证。切换归档或刷新时立即让旧请求失效，后台清理只作用于既有代次。 |

表内 GPUI 路径从 `native/src/app` 起算。预览借用核心库和桌面服务的解析、原图校验与来源保护逻辑。测试构建运行于隔离模式时，请求打开原图只显示阻止提示，Enter 会转入内嵌查看。

## 已落实的边界

- 文本最多读取 2 MiB。可安全读取前缀时明确标为“仅显示开头部分”，否则返回限额错误。按原字节解压，不套用显示编码。只读正文保留原换行与制表符，展示时按字素换行，按行保存 32 位偏移，单行超过 2 KiB 的组合字符按 UTF-8 码点切分。PageUp、PageDown、Home、End 和方向键在正文中导航。
- 图片输入最多 32 MiB，核验扩展名、文件头及可解码性。通用解码器限制单边 40,000 像素、总计 4,000 万像素、像素内存 192 MiB。AVIF 依赖 Windows WIC。GPU 预览只保留长边最多 1920 的静态图像。查看原图继续使用原始字节、来源校验、512 MiB 临时目录上限和系统查看器。
- 可复用归档的原始成员缓存上限为 64 MiB 和 64 项，最小化后为 4 MiB。缩略图读取时大于 1 MiB 的单项不加入该缓存。未确认可复用版本的来源不复用原始内容。
- 可见缩略图在布局完成后合并请求，间隔 24 ms 才开始首批，每批最多 6 项。按实际 BGRA 字节、成员名长度和每项 512 字节开销估算，缓存至多 96 项或 12 MiB。网格缩略图长边上限为 192 像素，较小或高密度网格为 176 像素。极大视口超出预算时优先保留可见键盘焦点，其他未入预算项回退为文件图标。这些限额不代表整个进程、解码器峰值或 GPU 驱动占用。
- 切回窗口、恢复最小化、重新显示预览或即将复制正文时会核对原包和格式策略。仅滚动缩略图时也会复核新显示范围。静止时不做持续轮询。与本窗口同路径的任务运行时暂停新预览及缩略图。底层仍根据实际输入核验版本。

## 复跑

在独立的 Windows x64 构建环境中使用 PowerShell 7.3 及以上版本，从工作树根目录执行。先准备离线 Cargo 依赖和可用的原生便携包，保留同目录下的辅助程序与发行运行时。输出目录须不存在。窗口脚本依赖与 `scripts/native-bench/workbench.py` 相同的私有桌面和 UI Automation 环境。

```powershell
. .\scripts\native-env.ps1
$env:CARGO_NET_OFFLINE = 'true'
.\qzip-gui\tests\native-safe.ps1 -Prefix 'preview::reviewed'
python -B -X utf8 scripts/test-native.py --offline --bin qing-zip -- app::forms::maintenance::preview:: app::image::cache::
python -B -X utf8 scripts/native-bench/preview.py --exe <解包目录>\qing-zip.exe --out evidence/browser-model/preview-repeat
```

`-Prefix` 只从已经审核的精确测试清单选择子模块。不要在工作主机运行未经筛选的桌面服务测试。窗口脚本创建独立临时目录、配置、进程组和私有桌面，保存 `workbench.json`、操作序列、窗口参数、截图及其 SHA-256。可用 `--cases` 后跟一个或多个下列名称。


| 名称 | 必需断言 |
| --- | --- |
| `text` | UTF-8 BOM、GBK、UTF-16 LE/BE BOM 和 Windows-1252 五份文本手工切换，错误的 UTF-8 选择会移除正文和复制入口。解压西欧文本后比对原始字节和目录，确认原包摘要不变。 |
| `limits` | 超过 2 MiB 的文本前缀中首尾可达，后续文字不可见。二进制控制符、未知扩展名、损坏、伪装和超过 32 MiB 的图片分别报错。快速关闭预览后新对话框没有迟到正文。 |
| `images` | 当前目录优先、相同叶名与不同路径、前后循环、列表复位、已选图片直达。自动查看和手动原图按钮被隔离模式拦截。按截图像素颜色和控件中的尺寸核对四张自生成 PNG。 |
| `grid` | 124 项图库中有一张损坏图片。对照另一归档的同名异色图片，核对首页、尾页、最小化与恢复、切标签、刷新和返回详情。保存整个进程组的三次内存快照。 |
| `password` | 临时生成的已知密码 ZIP 在提供密码前不显示正文。输入正确值后再删除一位，正文与复制入口必须消失。重新打开条目时再次核对。 |
| `changed_source` | 首次读取后只改写脚本创建的普通 ZIP 样本。旧清单必须拒绝再读，菜单刷新后只显示新内容，最后核对两份文件摘要。 |

## 定向回归

2026-12-29 在 Windows x64 上运行。下列服务检查和 UI 逻辑检查均使用独立配置与普通临时样本。

| 检查 | 结果 | 证据文件与 SHA-256 |
| --- | --- | --- |
| 版本、策略拒绝、在途取消、跨代清理、原图尺寸、坏图隔离、最小化缓存、错误翻译 | 新增服务测试 4/4 通过 | `evidence/browser-model/preview-service-tests.log` · `12a0eeb54cbb351a664e31741e6f4c860936b375b96b690868520372cb0d39ad` |
| 文本行索引与字素、图片顺序与选区、纹理预算和驱逐、策略变更 | UI 逻辑测试 10/10 通过 | `evidence/browser-model/preview-ui-tests.log` · `4840ca10c286003c4a57549b48abdbee6afc88df097c78ddbf7882a3ecbb9bd0` |
| 经审核的桌面服务清单 | 整体 139/139 通过，含 19 个预览测试，已包含前述 4 项 | `evidence/desktop/logs/intake-safe.log` · `d52b76a6062637375a83be6bed103a4c0f763830563c733a5dcf0b9540fa4dd4` |

上述策略测试注入不同的缓存令牌，未修改机器策略。服务检查不包括向备用数据流写入来源标记。未调用实际外部查看器，没有读写系统剪贴板，未改变关联。C3 场景仍需获准的可丢弃隔离环境。

## 真实窗口结果

2026-12-29 在 Windows 11 26300 x64、Ryzen 7 9800X3D、RTX 5090 D 上使用独立非激活桌面。主屏 3840 × 2160，144 DPI，模式 160 Hz。客户区 1680 × 1170 物理像素。模式值不能推断实际呈现帧率。

- 首轮 Debug `0398c0d8…` 六组中四组通过。`preview-1` 的 `grid` 与 `changed_source` 都在刷新一步打开了设置。脚本误用了旧版即代表设置的 F5。改用压缩包更多操作中的“刷新”后，同一程序两组复测通过，回执为 `evidence/browser-model/preview-2/workbench.json`。新增对同一视口后续缩略图批次的像素核验。
- 复核 `preview-1/limits/00-prefix.png` 后将正文高度对齐整行，复制入口移到固定页脚，并将退出按钮改为“返回列表”。对照 `preview-3/limits/00-prefix.png`，原先底部的半行字符已消失。150% 缩放仍可见外层滚动条接近占满整个窗体内容区，待通用组件修订后再查。
- 新 Debug x64 `21b279b35d1bf0a8071266a59386f4852e92bb8720dd2a3affe63ecc39121731` 六组全部通过，进程正常退出，未遗留子进程。`evidence/browser-model/preview-3/workbench.json` 的 SHA-256 为 `d57fb873f0ced23b2730e3264566331f3d049f478891b419cb0b835278244550`。`python -B -X utf8 scripts/native-bench/audit_workbench.py --pixels browser-model/preview-3` 复核 6 个私有桌面和 50 张图的清单、摘要与非空像素。`grid/00-later-batch.png`、`grid/04-same-name-new-source.png`、`changed_source/01-stale.png` 可对照批量加载、同名异色和过期拒绝。

该 Debug 包内的 `obz.exe` 摘要为 `f75cf0a6971e6fbdf9678e5c35bc8dbebebb77e33f40791f143f3e6ca770c305`，`obz-worker.exe` 为 `610edd125bb6a9bb6a4477b209296922f4db857c8c4e8a849bd85672a6486661`。本地使用核对过 `provenance.json` 的 7-Zip 和 NanaZip 运行时。此处没有验证完整发行清单。

### 性能排查记录

`preview-3/grid` 的 7.18 秒窗口生命周期包含人工等待、截图、恢复窗口、切换标签和刷新。Windows JobObject 累计进程计数为 258，程序恢复后的快照有 qing-zip、NanaZip 控制台与 conhost 三个进程。累计计数不等同于并发进程数。单次 Debug 功能回归发现的问题需在独立的 Release 场景复查。该样本不足以评判启动、滚动帧率、长期内存或压缩吞吐量。

## 缩略图专项基准

`scripts/native-bench/preview_grid.py` 只比较可信的 x64 原生便携构建。每轮为每个构建、每个样本独立启动一个窗口，保持默认客户区和显示比例。双构建模式按轮次交换执行顺序，分别剔除第 0 轮校准。两个样本都使用 124 张 160 × 96 的单色 PNG，每张有独立标记色。固定 ZIP 名称、成员名、时间和排序。Store 样本 SHA-256 为 `e85ca4f8d6188a17d6c327ff0ecf26a95010d1ab9a4ad45a91f93408b321cfef`，Deflate 样本为 `5c9210a18741772d1a82a725903fd5486841ce1b09804adb17bfc4a7c1af1ca5`。每次打开后复核原包摘要，开始和结束都比对完整便携包的可执行文件与运行时摘要。

```powershell
python -B -X utf8 scripts/native-bench/test_preview_grid.py
python -B -X utf8 scripts/native-bench/preview_grid.py --baseline $baseline --rounds 7 --out evidence/browser-model/grid-baseline
python -B -X utf8 scripts/native-bench/preview_grid.py --baseline $baseline --candidate $candidate --rounds 7 --out evidence/browser-model/grid-pair
python -B -X utf8 scripts/native-bench/preview_grid.py --audit evidence/browser-model/grid-pair/preview-grid.json
```

其中 `$baseline`、`$candidate` 均为对应便携目录中的 `qing-zip.exe` 路径。每次统计保留原始点、计数、中位数、P95、P99 和最大值。尾部按最近秩计算，7 轮的 P95 和 P99 都等于最大观测值。

- 先通过 UI Automation 找到“大图标”菜单项，点击发出时开始计时。校准时记录完整可见图块的位置。后续各轮固定坐标，完整后重新验证可见项、位置、显示器、DPI 和客户区。默认视口有 28 个完整图块，边缘只显示一部分的行不计入像素门槛。
- 每次只通过 `PrintWindow` 读取所属窗口，对每块中部像素按各通道允许偏差 5 检查。记录首次出现任意匹配及所有图块同时匹配的观测上界、前一观察点和单次读取开销。两次取样之间休息 12 ms。最后保存未修改截图并核验像素、窗口正常退出与子进程清理。该时间包含观察成本，不能据此推断屏幕实际呈现时间、刷新率或物理输入延迟。
- Windows JobObject 计数从切换展示方式前到整屏颜色正确、只剩主程序并连续 240 ms 没有新进程时结束。因此包括边缘部分行的后台工作、辅助进程及控制台宿主。CPU 为进程组用户态和内核态之和，内存只在阶段末记录稳定成员的私有工作集。记录阶段首尾的编译器进程作为干扰线索。
- 2026-12-29 使用 ab4 完整便携版 `cb136722…` 排练。每种方式 1 次校准、1 次正式采样。Store 首个匹配为 249.0 ms，全部 28 个匹配为 1,123.5 ms。Deflate 分别为 241.5 和 1,091.9 ms。四次 JobObject 累计进程数增量均为 76。`evidence/browser-model/grid-rehearsal/preview-grid.json` 摘要为 `3f72103fc2535f119db0a9aba8b1cb92f308495b32a56679facf0411ccd92526`。排练用于确认读取路径的开销在 Release 中也存在，不能替代同版本配对测量。

代码对照中，`qzip-rs/src/engine.rs` 的 `with_preview_batch` 共享清单和输入锁。`read_preview_entry` 对普通 ZIP 的各项仍分别调用 `engine_stream::bounded_member_preview`，由 `capture_member_preview` 启动程序。进程组的合计计数还包括其他工作进程，没有将全部 76 个进程都归为某个特定可执行文件。

## ab5 便携包的未优化基线

2026-12-29，Windows x64，144 DPI、160 Hz 显示模式、1680 × 1170 客户区。构建提交 `9a8b026`，`qing-zip.exe` 的 SHA-256 为 `fd744b367525b0fc57ddae66d48894d9e5b18459522c0957ace54808f73c4f36`。以下路径均相对于 `evidence/browser-model`。

| 场景 | 证据 | 结论 |
| --- | --- | --- |
| 六组文本、图像、密码、缩略图和改写来源 | `preview-ab5/workbench.json` · `e4dbaee789879f83224f6207e12bbe776e8167ad84444e5b1e437660dfc029d5` | 6 个私有桌面、50 张截图通过自动检查。150% 缩放下的 `limits/00-prefix.png` 不再出现整幅等高的外层滚动条。 |
| CRC 不符、流式写入的 ZIP、缩略图回访 | `integrity-ab5/workbench.json` · `b7496223cec825cbbfc2ec6013ccce699d7d2a7e787f160518382cf8c4c50900` | 4 个私有桌面、22 张截图。Store 和 Deflate 归档中各自损坏的两个成员无法预览，两个相邻成员正常。带数据描述符的普通 ZIP 正常显示。核对 98 张不同标记色的图片后按 Home 重新显示首屏。 |

自动断言和 `audit_workbench.py --pixels` 均通过。视觉复核另发现 `integrity-ab5/store/03-narrow-end.png` 中 744 × 524 逻辑像素窗口的末行被页脚遮挡，`00-text-crc.png` 仍显示英文控制台日志。提交 `b5a4c63` 调整正文可用高度和已知错误的中文诊断，并增加了末行与页脚的相对位置、标记行高度以及 CRC 中文提示断言。定向 UI 测试 11/11、服务测试 4/4 通过，分别见 `preview-viewport-tests.log`、`preview-diagnostics-tests.log`。此处原包截图保留上述问题，不将后续代码修复视为已通过窗口回归。

### 同一构建的两组量测

每组分别对 Store 与 Deflate 做 1 次校准及 7 次正式采样。每次都核对 28 个完全可见图块的实际像素。表中时间为毫秒，每格为中位数 / P95，P99 与 P95 相等。CPU 含辅助进程及控制台宿主。

| 组别与方法 | 任意图块 | 全部 28 个 | 进程组 CPU | 累计进程增量 | 首尾可见编译器的轮数 |
| --- | --- | --- | --- | --- | --- |
| 首组 Store | 242.473 / 263.111 | 942.082 / 989.396 | 1078.125 / 1109.375 | 76 | 2/7 |
| 首组 Deflate | 241.727 / 245.479 | 927.661 / 944.484 | 1109.375 / 1296.875 | 76 | 1/7 |
| 复测 Store | 242.641 / 264.904 | 918.088 / 981.505 | 1109.375 / 1468.750 | 76 | 2/7 |
| 复测 Deflate | 242.237 / 242.545 | 917.708 / 972.896 | 1078.125 / 1265.625 | 76 | 1/7 |

首组 `grid-ab5/preview-grid.json` 的 SHA-256 为 `654ac75475a52689932b9bc1599062e0ee9e57874f25f7de8c51ce4825ecb350`，复测 `grid-ab5-repeat/preview-grid.json` 为 `00677feb5934b8fc781c96f2343a3d24e0f2eb03d673273e1de5a409713db011`。两组各自在第 1 轮 Store 和 Deflate、第 2 轮 Store 的首尾采样见到编译进程。未删除受干扰点，未据此作跨版本结论。两组全部 32 次含校准的进程增量均为 76。

### 增强窗口回归

以下命令在同样的私有桌面环境运行。除上述四组，还包含最小化期间改写普通临时输入，以及在隔离临时配置中添加和选用唯一已知密码。后者不保存填有密码的界面截图，不记录密码内容，先核对临时应用数据目录，结束时检查临时密码本的 DPAPI 文件头、配置中无样本密码明文、选用记录后密码本字节未变。测试不访问已有密码本。

```powershell
python -B -X utf8 scripts/native-bench/preview_integrity.py --exe <解包目录>\qing-zip.exe --out evidence/browser-model/integrity-repeat
python -B -X utf8 scripts/native-bench/audit_workbench.py --pixels browser-model/integrity-repeat
```

- `store`、`deflate`、`descriptor` 生成两篇文本、两张纯色图片。前两种各将一篇文本和一张图片在本地头与中央目录记录的 CRC 改为错误值，成员实际内容不变。先独立验证两项校验不通过、两项正常。第三种为未损坏、带描述符的 ZIP。检查中文诊断、邻项、缩略图、暗色界面和窄窗按 End 后末行的位置。
- `eviction` 从 124 张不同标记色的图片中向下滚动，逐帧检查完整可见区。已验证不同颜色超过 96 个后，按 Home 返回核对首屏。该测试验证用户看到的结果，具体缓存逐出顺序另由逻辑测试覆盖。
- `restore_changed` 在显示正文时最小化窗口，原地改写脚本生成的 ZIP。恢复后检查旧正文与复制入口消失，只有刷新清单、重新打开后才看到新正文。
- `vault_refill` 通过 stdin 交给命令行工具创建已知密码压缩包。手动输入和从密码本选择相同密码之间，必须清空旧正文与复制入口，只有明确点击“使用密码预览”才重新显示正文。

2026-12-29 使用包含 `b5a4c63` 的 Debug x64 构建 `7e555723032a9b8c0de14f84666741aa3c5201442987953f22fc08645b9bef40`。6/6 组通过，6 个私有桌面、29 张截图通过复核。`integrity-debug1/workbench.json` 的 SHA-256 为 `658515c8827d42e8c016e58e498aaf54137430811848633c9d6282f000714181`。重新检查 `store/03-narrow-end.png`，窄窗末行完整可见，UI Automation 报告该行底部在 y=629，固定操作按钮顶部在 y=670。对照 `store/00-text-crc.png`，CRC 诊断已改为一行中文。本组尚未启用批量 ZIP 候选读取器。

### 普通 ZIP 小图批量读取候选

`dbc6c9a` 仅接入批量预览回调。先执行原有归档修订核对、权威清单和整棵路径树检查，再以同一个受保护文件句柄验证中央目录顺序、原始名称、方法、长度、CRC 与文件布局。最多 512 个成员，单批 2 至 8 张图片，每张压缩前后均不超过 1 MiB。只接受 Store 或 Deflate，检查压缩数据是否恰好消耗完、输出长度与 CRC。每 64 KiB 重新检查取消状态。单项、带密码、任何成员加密、指定编码、分卷、受限机器策略、描述符、无法确认布局或条目身份时继续走原有读取器。已经确认损坏的成员单独报告错误，不会用其他路径绕过该错误。图像解码、原图、正文和解压流程不变。

2026-12-29 的 x64 Debug 定向验证通过 9/9 项。测试在临时配置目录中执行。日志 `evidence/browser-model/zip-tiles-parity.log` 的 SHA-256 为 `056ff3e2d2765d6a7db7110a79b092f95107275900dd16291ffe47bdad7843ab`。以下命令只执行已审核的普通文件样本，应在独立配置的 PowerShell 进程中运行。

```powershell
. .\scripts\native-env.ps1
$profileRoot = [IO.Directory]::CreateTempSubdirectory('qing-tiles-')
$env:TMP = $env:TEMP = $profileRoot.FullName
$env:LOCALAPPDATA = $profileRoot.CreateSubdirectory('local').FullName
$env:APPDATA = $profileRoot.CreateSubdirectory('roaming').FullName
$env:QING_ZIP_ISOLATED = '1'
$cases = @(
    'engine::zip_tiles::tests::exact_members_with_duplicate_leaf_names_follow_the_validated_listing'
    'engine::zip_tiles::tests::corruption_fails_one_member_and_keeps_the_neighbor_readable'
    'engine::zip_tiles::tests::deflate_requires_stream_end_exact_range_and_declared_length'
    'engine::zip_tiles::tests::cancellation_and_caller_limits_are_enforced_after_qualification'
    'engine::zip_tiles::tests::single_password_codepage_policy_and_non_image_requests_keep_the_engine'
    'engine::zip_tiles::tests::unknown_or_conflicting_metadata_never_enters_the_small_image_reader'
    'engine::zip_tiles::tests::reviewed_batch_dispatch_checks_authorization_limits_and_independent_crc'
    'engine::zip_tiles::tests::ordinary_descriptor_archives_remain_readable_with_existing_engine'
    'engine::zip_tiles::parity::store_and_deflate_match_original_bytes_crcs_and_error_positions'
)
cargo test -j 4 --locked --offline --manifest-path qzip-rs/Cargo.toml --lib -- --exact --test-threads=1 @cases
```

独立对照用 4 个新建的普通 ZIP，分别覆盖 Store 和 Deflate 的完整样本与两个指定成员 CRC 错误的样本。每包以打乱的顺序读取 8 项，将单项原路径返回值与批量路径逐项比较。32 对中 28 项字节、长度及 CRC 全部相同，4 个指定错误位置均拒绝，未选中的项目没有进入回调，输入归档字节保持不变。样本验证读取器传输字节，图像解码和真实窗口性能由上面的实窗脚本单独验证。

### ab5 与 ab6 的成对 Release 对照

2026-12-29，Windows x64，同一显示器、同一客户区 1680 × 1170、DPI 144、系统报告 160 Hz。ab5 使用 `9a8b026`，ab6 使用 `bd54fa56a61f157d09814f3eaac936e631f0ad46`，两份便携包主程序的 SHA-256 分别为 `fd744b367525b0fc57ddae66d48894d9e5b18459522c0957ace54808f73c4f36`、`610668e4c7ea4a47c8047c7d0a404359dc5e155d5aa2703c023bdf8d54e3568b`。这两个阶段构建还包含其他工作台改动。本次对照支持在受测场景保留候选，不能由此推断普通解压、其他格式或大图解码也会获得同样提升。

```powershell
$base = 'dist/ab-workbench-5/qing-zip-0.19.0-dev.1-portable/qing-zip.exe'
$next = 'dist/ab-workbench-6/qing-zip-0.19.0-dev.1-portable/qing-zip.exe'
python -B -X utf8 scripts/native-bench/preview_grid.py --baseline $base --candidate $next --rounds 7 --out evidence/browser-model/grid-repeat
python -B -X utf8 scripts/native-bench/preview_grid.py --audit evidence/browser-model/grid-repeat/preview-grid.json
```

每份 ZIP 包含 124 张 160 × 96 的独立纯色 PNG。Store 样本 SHA-256 为 `e85ca4f8d6188a17d6c327ff0ecf26a95010d1ab9a4ad45a91f93408b321cfef`，Deflate 为 `5c9210a18741772d1a82a725903fd5486841ce1b09804adb17bfc4a7c1af1ca5`。每种方法、每个构建各做一次校准，之后做 7 对正式采样，每轮交换两版先后顺序。32 次私有桌面启动都从无待退出清单进程的详情列表切换到大图标，核对同一组 28 个完整图块中心像素、归档摘要、窗口位置与子进程退出。所有轮次首尾都未见编译器。测量起点是向所测窗口派送点击，时间止于 PrintWindow 抓取完成，是观察上界。最后一帧探针自身中位约 12.5 至 12.9 ms。CPU 包括整组进程并计至子进程退出后稳定 240 ms。私有工作集为同一稳定时点的读数，不能代表峰值。各格为中位数 / P95，样本仅 7 次，P99 与最大值均等于 P95。

| 构建和方法 | 首个图块 ms | 全部 28 张 ms | 进程组 CPU ms | 新增进程数，所有轮次 | 私有工作集 MiB |
| --- | --- | --- | --- | --- | --- |
| ab5/store | 242.240 / 248.777 | 942.381 / 948.922 | 1078.125 / 1468.750 | 76 | 35.34 / 36.13 |
| ab6/store | 92.553 / 93.007 | 167.444 / 168.381 | 187.500 / 359.375 | 6 | 33.94 / 35.11 |
| ab5/deflate | 242.182 / 250.524 | 942.254 / 966.699 | 1109.375 / 1156.250 | 76 | 34.93 / 35.29 |
| ab6/deflate | 92.461 / 92.748 | 167.373 / 173.013 | 171.875 / 296.875 | 6 | 33.83 / 33.90 |

两类样本全部 14 对中，ab6 的首个图块和全部 28 张的观察时间均缩短，完整时间的中位数分别下降 82.23% 和 82.24%。每轮新增进程数从 76 降至 6，CPU 中位数分别下降 82.61% 和 84.51%。决策限于符合前述资格的普通 ZIP 小图，继续保留单项与其他输入的既有路径。

原始回执 `evidence/browser-model/grid-ab5-ab6/preview-grid.json` 的 SHA-256 为 `9be4c6a24840931c0d70c186c8094f2f215752973dddd2d0715f6d49997c601d`。同目录的 `baseline-store-01.png`、`candidate-store-01.png` 可直接对照。没有用截图推算实际屏幕帧率，也未在此组测试物理键鼠或 GPU 呈现延迟。

## ab6 同版 Release 功能回归

2026-12-29，x64 便携包 `bd54fa56`，主程序 SHA-256 `610668e4c7ea4a47c8047c7d0a404359dc5e155d5aa2703c023bdf8d54e3568b`。私有桌面、独立临时配置、普通 ZIP 样本。在同一包内复跑基础预览、完整性和格式检查。输出文件保持 ZIP 原始字节，外部查看器由隔离模式阻止。

```powershell
$exe = '<解包目录>\qing-zip.exe'
python -B -X utf8 scripts/native-bench/preview.py --exe $exe --out evidence/browser-model/preview-repeat
python -B -X utf8 scripts/native-bench/preview_integrity.py --exe $exe --out evidence/browser-model/integrity-repeat
python -B -X utf8 scripts/native-bench/preview_formats.py --exe $exe --out evidence/browser-model/formats-repeat
python -B -X utf8 scripts/native-bench/audit_workbench.py --pixels browser-model/preview-repeat browser-model/integrity-repeat browser-model/formats-repeat
```

| evidence/browser-model 下的目录 | 通过 | 启动 | 截图 | workbench.json 的 SHA-256 |
| --- | --- | --- | --- | --- |
| preview-ab6 | 6/6 | 6 | 50 | `6d3f4bed6438cb2b2c9799cad1645e860e24ee607d87ed3b34e184eda27ea59b` |
| integrity-ab6 | 6/6 | 6 | 29 | `e5a32c473eb1bd96af23ef188cfe7344cd0c589a03598f56c2e054cdf170ef6a` |
| formats-ab6-r2 | 2/2 | 8 | 25 | `ca22875fce567e0aca3af5b77c1078004476ed502c6857b7b7c66dfca51ba8ee` |

- P01 逐项验证 49 种文本后缀和 10 个特殊文件名，包含大小写混合、点文件、README 与 Dockerfile。按空格后需同时看到文件独有内容及复制入口。未向系统剪贴板写入数据。文本类型只控制能否预览，编码、大小与二进制拒绝另由基础组覆盖。
- P02 用 Pillow 12.2.0 生成 PNG、JPG、JPEG、GIF、WebP、BMP、TIF、TIFF、ICO 和 AVIF 的普通单帧图像。逐项核对实际尺寸、截图中的色块，以及大图标视图对应项目的中心像素。10 种后缀全部成功。AVIF 需要系统现有 WIC 解码器。未安装解码器的机器应给出明确诊断，脚本单列该分支。
- 首轮 `formats-ab6/rasters/failure.png` 的 AVIF 色块为 RGB (197, 76, 195)，与 Pillow 的 (187, 55, 191) 不同。为核对 Windows 端是否正确呈现，将同一份内存样本独立交给系统的 WPF BitmapDecoder，得到 (197, 76, 195)。复测保留两份色值，以 WIC 为 Windows 显示参考，所有图像均保持逐通道误差不超过 5。该检查验证系统解码后的呈现，不保证不同 AVIF 解码器的色彩管理完全一致。
- P03 同一包再次核对 CRC 损坏隔离、带描述符输入、124 张图来回滚动、最小化后改写普通原包、切标签、切换已知密码。后台重新核对后的旧正文已消失。此轮不涵盖重新核对完成前的个别帧、GPU 原生分配峰值、真实机器策略更改、原图外部查看器和来源标记写入。

## 最小化与重新核对预览

2026-12-29，`af5f015` 的预览改动，x64 Debug 主程序 SHA-256 `5e0b5a838880fa258074ef47c00d584c8b2aca3d6e113002611f9cd1af789116`。使用 G 盘隔离临时目录、私有桌面、独立配置和自行生成的普通 ZIP。`audit_workbench.py --pixels` 核对下列两组共 4 次启动、15 张截图。

| evidence/browser-model 下的目录 | 通过 | 截图 | workbench.json 的 SHA-256 |
| --- | --- | --- | --- |
| resume1-preview_restore | 3/3 | 11 | `8458526ca7ae5c8f578681c35406745e0688df890f0ef8ae8abf0998bd14d694` |
| resume1-preview_integrity | 1/1 | 4 | `fbf1a47cc6ede2e96a1cacdd63f4d705af44fb8fd66d89d5bd79a04c2819d08f` |

- `text_position` 在 900 行文本按 End 到末行，最小化恢复、再从“解压当前文件”取消返回后，末行 UIA 矩形均与初始 `[306, 936, 1374, 969]` 相同。两次核对时间很短，轮询均未采到中间状态。未向系统剪贴板写入文本。
- `picture` 打开 1920 × 1920 PNG，两次最小化后恢复，核对尺寸和截图像素。两段核对期间分别取得 67 和 72 份 UIA 快照，均没有解压、复制、打开原图、前后切图入口。第三次恢复后立即关闭并打开文字项，前一张图片没有覆盖新预览。这些是 UIA 轮询结果，无法据此排除逐帧闪烁。
- 同一次 `picture` 的 Job 只有主进程，最小化前后两对私有提交字节数分别为 243318784 → 228536320 和 243728384 → 228945920。两次均减少 14782464 字节。只记录本轮 Debug 观察值，未测显存释放、峰值或 Release 性能。
- `picture_changed` 与 `restore_changed` 在最小化期间改写本用例的临时 ZIP。恢复后提示版本失效，图片的两种目标色或两个版本的正文均未显示，相关预览命令不可用。刷新再打开才看到新内容，原包保持脚本写入的字节。

复跑用 `preview_restore.py` 全组与 `preview_integrity.py --cases restore_changed`，各自传入 `--exe`、不同的 `--out`。仍需用同一 Release 包复测，并在真实显示器上观察恢复首帧与交互。

## P01–P03 多层弹窗与窄窗口检查

2026-12-29，Windows x64 Debug、144 DPI、私有桌面、全新隔离配置。输入均为 G 盘临时目录内由脚本生成的普通 ZIP。未操作用户剪贴板、真实系统关联或外部查看器。核对预览弹窗、图标视图与桌面服务的调用后，新增了两处原有脚本未覆盖的情形。

### 发现与修复

以 `552bf4b5398d2caced578fa9ffcb5e597e97000ea98f6fdd8168d0fe3a027877` 为修复前主程序，原有 13 例、13 次启动、83 张截图全部通过，见 `evidence/browser-model/resume12-preview-audit.log`。新增的两例都复现问题，独立失败回执保存在 `resume12-preview_overlay`。修复后用同批素材重新启动验证。

- **P01 长目录。** 在 744 × 524 逻辑像素客户区查看长中文目录中的 451 行文档，按 End。旧版末行像素范围为 y=669–702，底栏复制按钮从 y=689 开始。父目录占用多行，正文底部被遮挡。`158cb40` 将这一行信息独立布局，显示一行，悬停提示和 UIA 使用完整文本。复测末行 y=594–627，按钮从 y=671 开始。脚本核对完整目录仍能通过 UIA 读取，按 Home 返回首行。对比图为两轮 `long_folder/02-last.png`。
- **P02 与 P03 陈旧缩略图。** 打开含 40 张同色图片和一个文本的图库，从文字预览进入“解压当前文件”，仅在临时 ZIP 内原位改写为新内容。退出子窗后，原预览正确提示版本失效，正文和复制入口均消失，但遮罩下仍能看到旧图。外侧图块采样点 (1574,305) 的 RGB 从原图 (248,17,45) 变为蒙层下的 (183,21,49)。`c28662e` 在弹窗层次变化时同步隐藏旧图块，复核通过后才允许重新显示。复测采样为文件类型图标 (173,183,194)，关闭后出现缩略图失效提示，刷新后才显示新版绿色图块及新正文。对比图为两轮 `guarded_grid/03-expired.png`，修复后另有 `05-current.png` 和 `06-current-text.png`。

### 修复后回执

主程序 SHA-256 为 `f437f8c5771e3fbf1eac00789ab5786bc1e300d69b13aa0c9bc474f0b53e5ade`。在 `scripts/native-bench` 下复跑对应脚本，各自传入 `--exe` 与新的 `--out`，按表选择 `--cases`。`evidence/browser-model/resume13-preview-audit.log` 已核对 15 例、15 次启动、91 张截图、哈希和退出状态。

| 证据目录 | 用例 | 通过 | 截图 | workbench.json 的 SHA-256 |
| --- | --- | --- | --- | --- |
| resume13-preview | text、limits、images、grid、changed_source | 5/5 | 46 | `9966f4b2faec80c2c2d19de9aaa208abf8dd759b51a65ec80964adf7952af558` |
| resume13-preview_integrity | store、deflate、descriptor、eviction、restore_changed | 5/5 | 26 | `bd95518f9e8111f0912d3283fb415b8c523fa565d5253704b02acdc143b48ad1` |
| resume13-preview_restore | text_position、picture、picture_changed | 3/3 | 11 | `2824c3540be3fbe12e33a3d40c834165a7bb0a4247fdf9c6ed15cabd36bc2f4b` |
| resume13-preview_overlay | guarded_grid、long_folder | 2/2 | 8 | `6142f837e8cf9bc74edc130c43e4ca48bca870649ad5aaec0b6798acf73f0d51` |

这两轮只验证功能与呈现。新增的截图和 UIA 采样能证明受测状态的内容与位置，无法证明所有过渡帧均无闪烁。当前批次未重复完整后缀清单、口令切换或机器策略变更。原图外部查看器、来源标记、可丢弃环境下的系统边界、真实 GPU 资源峰值及正式便携版仍须分别验收。

### 前景菜单与图块预算补查

同机同一私有桌面配置，新增 `preview_overlay.py --cases popup_scope`。在 `f437f8c5` 上打开文本编码菜单，UIA 仍能读到测试行 `private-fixture-line`。切换到大图标后打开“列表和视图设置”，UIA 仍能读到后台 `missing.png` 的缩略图错误。两种内容都由延迟布局的列表项生成，当时活动菜单已切换。原始回执在 `evidence/browser-model/resume14-preview_overlay/workbench.json`。

`7e9a014` 在构造列表时记录它属于哪个弹窗。延后生成的预览行、图库错误提示、表单数据行、来源标记和恢复清单行只向所属层提供 UIA 信息。复测编码菜单和视图菜单时，两份背景内容列表都为空，按 Esc 后相应内容恢复可读。两轮临时 ZIP 的 SHA-256 均为 `c4a11055ece9ce5d19b48249e68836511bdd1ea7f00ce832e320824c643738fa`，打开菜单前后不变。此次未验证真实读屏器播报、来源与恢复清单上的菜单组合。

`e913e28` 修复了图库的另一处边界。即使可见图块不超过 96 个，过长的成员名仍可能让 12 MiB 预算提前用完。列表现在为可见且符合缩略图请求条件的光标项预留空间。纯内存用例以 96 个长中文成员名核对末项保留、前序相对位置和总预算。没有创建真实的超长磁盘路径。缓存测试 5/5，`scripts/test-native.py --offline -j3 --lib --bin qing-zip` 通过 107 + 100 例。对应 `resume15-gallery.log`、`resume15-unit.log`，另有 `resume15-clippy.log` 记录应用层 Clippy 通过与依赖警告。

主程序 SHA-256 为 `71447cb60022b19caacd38caec80fa5a6e378fd2fa88a9b03aab09164190891c`。沿用前表四组命令，`preview_overlay.py` 包含三个用例。复测通过 16 例、16 次启动、94 张截图。`evidence/browser-model/resume15-audit.log` 含下列回执、截图和退出状态的检查结果。

| 证据目录 | 通过 | 截图 | workbench.json 的 SHA-256 |
| --- | --- | --- | --- |
| resume15-preview | 5/5 | 46 | `e06e3dec7d00a25a3bd7e5eeb4def4bbae278e364fc3919f317851b0e9b613bb` |
| resume15-preview_integrity | 5/5 | 26 | `ed32793ea7f0f270d512dbd0ceef1906271af91dfa40ad50753f24b748f3a5ac` |
| resume15-preview_restore | 3/3 | 11 | `51c8b536147c2de1beb384f66d478f3b0b7686b4c0341f6f0c5a7ba28c1b0601` |
| resume15-preview_overlay | 3/3 | 11 | `e0d9dee9cae1f9ac91585a8cb96b600309dc136462c79a10b9f735e78912b9a3` |

## P01 只读正文的部分选择

`4d3cb89` 将正文作为一个可聚焦文档注册给 GPUI 和 UI Automation。正文按可见行生成，用 UTF-8 字节偏移定位选区。显示时展开制表符并按字素换行，复制仍取解码后的原有换行、制表符和字符。单段超长组合字符按上述 2 KiB 边界保护排版。

- 鼠标可拖选、反向拖动、双击选词或连续三击选中一行。指针越过正文上下边界时，按越界距离和实际帧间隔滚动，松开后停止。焦点在正文内时按方向键逐字素或按行移动，Home 和 End 到当前显示行首尾，Ctrl 加 Home 或 End 到整篇首尾。Shift 可扩选，Ctrl 加 A 可全选。
- 无选区时页脚的“复制文本”针对当前已解码的预览部分。选中后显示“复制所选文本”。正文里的 Ctrl 加 C 和 Ctrl 加 Insert 只用于非空选区。只读正文按 Enter 不提交解压。预览仍允许从页脚进入单项解压，关闭子窗口后重核版本。
- 复制开始前确认当前标签、成员和任务状态，后台复核归档版本和格式策略后才取文本切片。只有原面板仍可用、内容未被遮挡且没有新的复制请求时才交给剪贴板。最小化与核验期间隐藏正文和相关操作，通过核验后恢复原滚动和选区。

2026-12-29 UTC，Windows x64、144 DPI 私有桌面、独立配置。仅操作脚本临时目录中的普通 ZIP 和文本。Debug `3f99edbc073778ae967d3a0d7752cc3685ac7626ce5a2c10d4fb46c406aa2207`。构建、严格 Clippy 和隔离测试见 `evidence/project-state-03-{build,clippy,test}.log`，库 123 例、主程序 116 例。窗体验收回执位于 `evidence/browser-model/`。`resume23-audit.log` 核对 19 次启动与退出、101 张截图和像素。

| 证据目录 | 用例 | 通过 | 截图 | workbench.json 的 SHA-256 |
| --- | --- | --- | --- | --- |
| resume23-workbench_preview_selection | 全部 | 3/3 | 7 | `0d35699bd0645cb79635c0c9a9a23c8e571487424e8267f9abe415eef965a9f1` |
| resume23-preview | text limits images grid changed_source | 5/5 | 46 | `2466c19e4650e332dedd5dce6bde00936171f5756148c68dd5d9a85d0770b6ee` |
| resume23-preview_integrity | store deflate descriptor eviction restore_changed | 5/5 | 26 | `e1570189da5bf9e1166204825ea240754ed80e1727bad8d148f50351fb244979` |
| resume23-preview_restore | 全部 | 3/3 | 11 | `75cd5e8a0f1fb6179c54f7ab5a91471e5be029d10ef516b6db0a70453ac0324f` |
| resume23-preview_overlay | 全部 | 3/3 | 11 | `a56f933c75bd3ffcfcdc2ed28e1051c6b8612cc23ff09363d2cc061b589ae3ac` |

复跑新脚本前，核对可信原生程序的 `ui/clipboard.rs` 隔离分支和程序 SHA-256，设置仅本次脚本使用的 `QING_TEST_PRIVATE_TEXT_SHA256`。按前文步骤提供独立的 `--exe`、全新目录 `--out`，运行 `scripts/native-bench/workbench_preview_selection.py`。私有桌面启动器设置 `QING_ZIP_ISOLATED=1` 并创建专用配置，程序仅向同进程的 `Private::Text` 提交临时文本。脚本核对复制按钮成功通知，未访问或读回系统剪贴板。

第一轮 `changed/01-refused.png` 证明了同路径换包会拒绝复制，也暴露出错误下方仍保留旧选区和操作入口。`d5413eb` 让失败的复核使已有正文一并过期，重复操作前撤下同一面板上次的成功通知。复测在同一面板先成功复制，再替换脚本 ZIP，再次复制。界面只保留错误原因和关闭操作。暗色实窗在 500 行文档越过视口下缘拖动并松开，观测到列表从第 0003 行开始，250 毫秒后可见范围不再移动。亮色样本包含中文、制表符、组合重音、表情和 CRLF，覆盖文档焦点、跨行选择、按方向键收拢选区、Enter 防误提交、最小化和关闭解压子面板后保留选择。两次恢复取样都没有捕获到短暂的复核帧，不能据此确认每一帧的遮挡效果。

更新后的 Debug `3ed3379f3b1900f28154cba72bbf675a68daa3962d64d57b9dd47a4bf6f7c477` 通过离线构建、当前 crate 严格 Clippy（含测试）和 14 个定向单元测试。切片测试核对原始字符、反向选中、跨软换行、全选和无效字节边界。详见 `resume24-{build,clippy,tests}.log`。依赖仍有未使用项及未来兼容警告。`resume24-audit.log` 记录四次正常启动与退出、十张截图和像素。另一轮的 16 个较广预览用例未在这份二进制上全部重跑。

| 证据目录 | 用例 | 通过 | 截图 | workbench.json 的 SHA-256 |
| --- | --- | --- | --- | --- |
| resume24-workbench_preview_selection | 全部 | 3/3 | 7 | `7e24a5948d0e27e0ff408cf0f32c7f05612d1e7f3c9b9067be255acb8c474d87` |
| resume24-preview_restore | text_position | 1/1 | 3 | `03b77385eb95ae549b5930c55cc60527278ead88369494d417501533c57445a5` |

尚需在专门环境核对实际修饰键、输入法、真实剪贴板、双击和连续三击、读屏播报、窗口外持续拖动以及高刷新率表现。这组结果只证明普通样本的功能回归，不用于评估 Release 性能。

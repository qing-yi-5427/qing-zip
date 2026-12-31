# Windows 帧提交与快捷任务诊断

这些脚本仅在用户授权的本地测试环境运行。正式 A/B 的输入、窗口、退出和证据要求见 [基线说明](baseline.md)。诊断与正式启动性能测量分开进行。

## 时间点与边界

- 旧版 `legacy_ui.py` 的 `requestAnimationFrame` 只观测网页回调。`paired_ui.py` 使用相同取图接口确认两个版本的可见终态。两者都不能计数实际提交给 DXGI 的帧。
- `presents.py` 观测自己启动的应用进程和同一 Job 的子进程。Windows DXGI 事件提供提交开始与结束时间。滚动期间按进程、事件类型和交换链分别计算相邻提交起点间隔、单次调用耗时，以及大于两个显示周期和大于 50 ms 的次数。交换链只写序号，不保存地址。拒绝不匹配的事件、丢失缓冲和不完整的提交对。
- 真正呈现在屏幕上的帧还会受合成、丢弃、遮挡、刷新策略和显示器影响。现在的 Windows 要求 [DwmGetCompositionTimingInfo](https://learn.microsoft.com/en-us/windows/win32/api/dwmapi/nf-dwmapi-dwmgetcompositiontiminginfo) 使用空窗口参数，不能用它给某个私有 HWND 归因。私有桌面结果不能证明前台达到了指定刷新率。

## 临时事件会话

测试仅使用当前令牌已有的权限。Windows 提供的 [StartTraceW](https://learn.microsoft.com/en-us/windows/win32/api/evntrace/nf-evntrace-starttracew) 与 [EnableTraceEx2](https://learn.microsoft.com/en-us/windows/win32/api/evntrace/nf-evntrace-enabletraceex2) 控制临时 ETW 会话。权限不足时中止，不请求提升权限，不更改用户组、注册表、显示模式或永久追踪设置。

1. 在独立 Windows Desktop 创建受测进程，待十万项首屏匹配，核对 Job 成员和窗口所有权。应用进入 Job 后才恢复执行。最多接受八个已验证 PID。
2. 用随机名称新建一次性普通会话，唯一提供程序为 `Microsoft-Windows-DXGI`。使用 Windows [进程筛选](https://learn.microsoft.com/en-us/windows/win32/api/evntprov/ns-evntprov-event_filter_descriptor) 和 [事件编号筛选](https://learn.microsoft.com/en-us/windows/win32/api/evntprov/ns-evntprov-event_filter_event_id)。禁止无筛选回退，禁止内核记录器、DWM、调用栈和其他应用。启动失败时不接管已有会话。
3. 本机提供程序清单报告 `42/43` 为 Present、`55/56` 为多平面叠加、`178/179` 为 IDXGISwapChain_Present。只统计成功调用，[DXGI_PRESENT_TEST](https://learn.microsoft.com/en-us/windows/win32/direct3ddxgi/dxgi-present) 和返回其他状态的次数另记。不同类型可能对应同一帧，不相加。
4. 仅向校验过的私有客户区中心发送滚轮消息。发送间隔以显示周期为目标，同时记录实际输入间隔。测量区间内不截屏、不启用 UIA 或 CDP。停止会话后复核列表文字区域发生变化，保留结束图供人工核对滚动行为。
5. 通过 [ControlTraceW](https://learn.microsoft.com/en-us/windows/win32/api/evntrace/nf-evntrace-controltracew) 在 `finally` 中停止本次会话，并按其唯一名称复查已不存在。每次回执必须有 `confirmed_stopped=true`。只在独立临时目录使用 [EvtQuery](https://learn.microsoft.com/en-us/windows/win32/api/winevt/nf-winevt-evtquery) 解读该会话的 ETL，读取失败不得改查系统日志。临时目录随本次诊断清理。第三方程序强制中止脚本可能打断清理，遇到异常必须先核对本次具体会话，不批量停止系统日志。

## 可复现操作

`$new` 需指向与交互回执相同的原生便携目录，`$run` 是保存该回执及校准截图的本地证据目录。输出目录必须未使用。默认每轮每个产品发 320 次向下滚轮消息。只测原生版本时可省略 `--baseline`。

```powershell
$bench = 'scripts/native-bench'
$old = 'evidence/baseline/release/qing-zip.exe'
$new = 'dist/0.19.0-dev.1-native-x64/qing-zip-0.19.0-dev.1-portable'
$run = 'evidence/paired-ui'
python -X utf8 "$bench/presents.py" --candidate "$new/qing-zip.exe" --baseline $old --paired "$run/paired.json" --rounds 3 --out evidence/dxgi-scroll
python -X utf8 "$bench/quick_trace.py" --candidate "$new/qing-zip.exe" --baseline $old --rounds 3 --out evidence/quick-timeline
```

私有桌面被遮挡时，DXGI 可能仅返回 `DXGI_STATUS_OCCLUDED`。此时默认命令应拒绝该轮。诊断时可以另起新目录，给 `presents.py` 添加 `--diagnostic`，读取 `result=occluded` 的请求间隔。该模式始终与 `result=success` 分流，不能作为显示帧率证据。

`quick_trace.py` 不使用 ETW。只读本次 Job 成员和脚本自己的目标目录，每约 5 ms 检查一次可见窗口、工作进程、输出目录、首个最终文件及完整文件集合。`worker_created_since_root_ms` 来自 Windows 进程创建 FILETIME 之差，其余观测用启动前单调时钟。工作进程可能早于轮询结束而未被看到，不能把缺测当作耗时为零。退出前后都做目录和内容复核，采样额外开销不并入正式快捷解压时间。

## 物理上屏的可行性复核

本节是对平台机制和工具实现的静态复核。没有切换桌面、改变输入焦点、跟踪用户应用或开始新会话。本次已有权限足以接收本任务进程的 DXGI 事件，不能据此认定屏幕实际显示了对应图像。

- [Win32 桌面机制](https://learn.microsoft.com/en-us/windows/win32/winstation/desktops)明确交互窗口站一次只有一个活动输入桌面。[SwitchDesktop](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-switchdesktop) 会把目标桌面显示出来并接收输入。同一会话中后台创建私有桌面可以隔离窗口消息，无法同时让它和用户当前桌面在物理显示器可见。另接显示器仍然属于同一活动桌面。
- [DXGI 状态码](https://learn.microsoft.com/en-us/windows/win32/direct3ddxgi/dxgi-status) 将 `0x087A0001` 定义为不可见。本文记录的是 ETW 停止事件的原始状态，不能由此推定交换链模式。微软还特别说明采用 flip 模式时不应收到此返回值。将来如果应用自己记录的返回值与这些事件不一致，应先核对交换链、测试标志和事件定义。即使一次 [Present](https://learn.microsoft.com/en-us/windows/win32/api/dxgi/nf-dxgi-idxgiswapchain-present) 返回成功，队列仍然允许后续帧取代已提交帧。
- [PresentMon 控制台](https://github.com/GameTechDev/PresentMon/blob/main/README-ConsoleApplication.md) 支持按进程选择记录对象。[跟踪实现](https://github.com/GameTechDev/PresentMon/blob/main/PresentData/PresentMonTraceSession.cpp) 在启用显示判定时还要关联 DWM、Win32k 和 DxgKrnl 等事件。合成器和内核产生的事件并不限于我们的 Job。只限制最终 CSV 的目标 PID 无法证明采集阶段只处理了本任务数据。因此本轮没有运行全局 PresentMon、WPR、GPUView 或 DWM 跟踪。
- 单独诊断 GPUI 可考虑在可见测试版的自有交换链记录 [GetFrameStatistics](https://learn.microsoft.com/en-us/windows/win32/api/dxgi/nf-dxgi-idxgiswapchain-getframestatistics)，以 [PresentCount 和 PresentRefreshCount](https://learn.microsoft.com/en-us/windows/win32/api/dxgi/ns-dxgi-dxgi_frame_statistics) 关联展示记录。它不适用于窗口化 bitblt 交换链，多屏或其他全屏程序会降低可靠性，发生 [DISJOINT](https://learn.microsoft.com/en-us/windows/win32/direct3ddxgi/dxgi-flip-model) 时须分段。现有旧版 WebView2 没有对等的自有采样点，此法只适合单边诊断。

后续物理对照需要获准的独立可见测试环境和相同硬件，两个版本均固定同一显示器、缩放、显示模式、可用刷新率及窗口尺寸。若要求整个采集过程始终只有目标 Job 的 PID，现有 ETW 路线无法覆盖 Windows 合成到实际显示这一段。可在独立设备上用只取测试窗口范围的外部高速摄像进行交叉验证，记录采样速率、时间同步误差和逐帧判据。虚拟机、远程重定向、离屏截图或定时窗口抓图只可作为相应环境的补充记录。

## 原生版被动窗口预检

`passive_scroll.py` 只支持原生窗口。旧版透明 WebView2 无法使用相同的输入禁用机制。通过这个入口取得的数值不能与私有桌面的 0.18.0 直接作可见窗口 A/B。此入口不使用屏幕截图、窗口抓图、录屏、光标移动、全局输入、窗口置顶或桌面切换，不读取其他窗口的画面、标题或控件。十万项测试 ZIP 与原版对照使用相同的生成器、文件名和排序。

默认运行在新建的后台私有 Desktop。先复制经过核对的三个程序和匹配的 runtime，只启动临时副本，使用独立的配置和临时目录。应用必须同时收到 `QING_ZIP_ISOLATED=1` 与 `QING_ZIP_BENCH_NOACTIVATE=1`，在显示前禁用窗口，设置 `WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW`，清除 `WS_EX_APPWINDOW`，跳过请求前台的代码。私有模式只在本次私有 Desktop 上的辅助线程内调用 [GetGUIThreadInfo](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-getguithreadinfo) 核对程序没有活动、键盘焦点或鼠标捕获窗口。不会改变接收用户输入的桌面。

```powershell
$bench = 'scripts/native-bench'
$gpu = 'evidence/baseline/ab7/gui-02-large/run.json'
$new = 'dist/ab-workbench-7/qing-zip-0.19.0-dev.1-portable/qing-zip.exe'
python -B -X utf8 "$bench/passive_scroll.py" --candidate $new --gpu-reference $gpu --out evidence/passive-private
python -B -X utf8 "$bench/audit_passive.py" --candidate $new --gpu-reference $gpu --private evidence/passive-private/passive.json
python -B -X utf8 -m unittest discover -s $bench -p 'test_passive*.py' -v
python -B -X utf8 "$bench/test_visible_job.py" -v
```

开发时可把 `--candidate` 改成 `native/target/debug/qing-zip.exe` 并附加 `--debug-copy`。调试版不能用于可见运行。未提供 `--gpu-reference` 则只记录缺测。回执在新目录的 `passive.json`，含本次脚本摘要、输入摘要、当前窗口信息、GPU 计数、提交间隔及会话关闭状态。通过 UIA 核实滚动前后自有列表第一项的序号变化，不在测量区间内调用 UIA。所有样本按目标显示周期发送约 1.5 秒定向滚轮消息。输入本身的调度间隔单独列出。

`test_visible_job.py` 不启动应用或打开窗口。它使用本机 pywin32 建立空 Job，验证重名时不修改已有对象，检查关闭后名称已释放，并在本进程的新线程核对无窗口枚举。测试核对真实 STARTUPINFO 字段赋值，进程创建入口由模拟对象替代。

如需额外验证 Windows 启动器的完整生命周期，可独立执行 `private_host_contract.py`，传入上文的 `--candidate`、`--sha256` 指定的已审查 build.json 摘要和未使用的 `--out` 目录。该脚本只在测试进程内部强制启动到新建的非活动桌面，另用加入该桌面的辅助线程枚举自有 GUI 线程。保留会话、输入、前台、窗口归属、Job、超时和关闭守卫。核对 UIA 首行，向该窗口投递 4 次滚轮消息并确认列表滚动。不取图、不跟踪、不切换活动桌面。仅作功能测试，不能替代被动预检。

### 可见模式的额外条件

仅在获准后才可向上述命令追加 `--approved-visible evidence/passive-private/passive.json` 并改用未使用的输出目录。不会等待用户变为空闲，不会自动重试，不注册计划任务。脚本先核对已打包 Release、私有预检回执、脚本、引擎、显示、输入样本、程序模块和测试配置。以下防护旨在降低干扰，仍不能确保短时显示一个窗口不会影响正在观看屏幕的人。

- 本地控制台必须处于自己的 Default 桌面，通知状态为 [QUNS_ACCEPTS_NOTIFICATIONS](https://learn.microsoft.com/en-us/windows/win32/api/shellapi/ne-shellapi-query_user_notification_state)。锁屏、演示、全屏、远程或会话身份无法核对时停止。只读 [GetLastInputInfo](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-getlastinputinfo) 的最近输入时间，空闲不足 15 分钟就退出。时间戳可能逆向跳变，任何变化都视为中断。
- 以随机 UUID 命名 Job，遇到重名、状态异常或已含进程时，关闭返回的句柄并退出。确认新建且为空后才启用关闭时终止成员的限制。以挂起方式创建隔离副本，加入该 Job 后再恢复。屏蔽真实输入和激活请求，使用 [SW_SHOWNOACTIVATE](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-showwindow) 及 [SWP_NOACTIVATE](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setwindowpos)。只枚举目标 GUI 线程的窗口。若窗口样式、线程、Job、DWM 遮蔽状态或进程检查失败就退出。
- 独立监督线程目标轮询间隔为 3 ms，只比较前台句柄是否变化，不记录它的值。发现输入、前台或会话变化、单次轮询间隙超过 80 ms、总时长超过 10 秒就请求结束本次 Job。定时检查不能保证在首个输入事件到达系统前完成终止。程序自身禁用窗口是另一层保护。系统长时间不调度进程、驱动阻塞或外部强制终止可能拖延保护和清理。回执保存检查次数和最大间隔。
- 跟踪必须只剩本次 GUI PID，其他工作进程仍在运行时放弃。窗口可见并收到非测试 `S_OK` 表示 DXGI 接受了提交。它不能证明用户实际看到该帧，窗口还可能被其他窗口覆盖。观察期间不采集其他窗口的内容来判断覆盖。

### 从私有预检到可见回执

自 `447564d` 起，`audit_passive.py` 可离线复核当前版本的预检，完全不创建窗口或启动跟踪。示例中的数据路径对应 ab7。改用其他候选时，必须使用该候选的十万项空闲回执、同一套测量脚本和未使用的输出目录。

- 重新读取主程序、辅助程序及运行时摘要，绑定 `build.json` 和本机的十万项输入。GPU 参考必须来自同一版本，候选 Job 成员稳定且原始计数可复算。
- 三个检查点分别核对禁用、无焦点、非置顶、未最小化、工具窗口和禁止激活。ETW 开始和结束时核对 Job 的活动进程和累计进程数，拒绝中途短暂创建子进程的样本。按唯一 PID、图像、事件编号、返回状态、间隔、丢失计数和停止后状态复核。
- 校验目标信号的分数、周期、窗口报告和适配器。GPU 计数从单个 Job PID 的原值重算，要求活动适配器路径齐全。未实例化的其他适配器可以缺测。缺失参考或读数不足的诊断仍保留，但不能进入可见模式。
- 私有回执可以记录至少 10 次不可见提交，用于证明流程和保护措施生效。可见模式必须至少有一个事件流含 10 次成功提交。两者均不得用来报告物理帧率。

启动可见模式前还会再次排除已有应用进程和互斥量，核实恢复目标线程时只有一层挂起。可见结果用下列命令离线复核。它只读取已完成的回执，检查私有回执摘要、采样先后、不同会话名、显示模式、窗口和监督计数，不会为缺少的回执启动应用。

```powershell
python -B -X utf8 "$bench/audit_passive.py" --candidate $new --gpu-reference $gpu --private evidence/passive-private/passive.json --visible evidence/passive-visible/passive.json
```

### 刷新周期和 GPU

用 [QueryDisplayConfig](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-querydisplayconfig) 查找与窗口所在显示器匹配的唯一路径，记录[路径设置的刷新率与目标信号](https://learn.microsoft.com/en-us/windows/win32/api/wingdi/ns-wingdi-displayconfig_path_target_info)的分数。依据目标模式 `vSyncFreq` 计算周期。重复或无效路径、运行前后模式不同的样本不予接受。此数是当前输出模式的标称信号周期，无法反映可变刷新率显示器每一次物理扫描时刻。

旧版私有桌面的空闲检查从 PDH 的 GPU Engine 实例中筛出本 Job 项目。被动窗口脚本进一步收紧范围，复用同机旧回执中已经核对的适配器 LUID 和引擎后缀。只用本次验证后的 PID 拼出完整的 `\GPU Engine(pid_…_luid_…_phys_…_eng_…_engtype_…)\Utilization Percentage` 路径，逐项调用 [PdhAddEnglishCounter](https://learn.microsoft.com/en-us/windows/win32/api/pdh/nf-pdh-pdhaddenglishcounterw)。不允许通配符、外部 PID 或全局回退。区间开始和结束[各采样一次](https://learn.microsoft.com/en-us/windows/win32/api/pdh/nf-pdh-pdhgetformattedcountervalue)，逐个引擎列出区间利用率。最大值代表最忙引擎的平均利用率，不能视为整卡负载、瞬时峰值或每帧 GPU 时间。系统合成、其他应用及未实例化引擎均不在统计内。驱动变化、机器重启或缺少实例都可能导致缺测，缺测不填零。

### 本机调试取证

- `evidence/baseline/noactivate-debug2/receipt.json` 和 `noactivate-debug3/receipt.json` 是早期调试副本。打开十万项归档，90 次及 160 次定向滚轮后首行从 0 变到 142 和 252。发现扩展样式还含强制任务栏标志，之后已从程序的被动路径中移除。首次直接跨桌面读取线程信息被拒，改用本次私有 Desktop 上的辅助线程复核。
- `evidence/baseline/noactivate-debug4/passive.json` 使用 SHA-256 为 `08b6aa7697ed1ae9a81c4b868e53b031979679b5c2d630e6329847d81282e68c` 的调试副本。三个检查点扩展样式均为 `0x08200180`，禁用、无焦点、非置顶。客户区 1680×1170，DPI 144。目标信号 3840×2160，159975/1000 Hz，每周期 6.250977 ms。240 次定向滚轮后首行变到 378，退出码 0，无子进程残留。本次仅见主程序及系统目录下的 79 个模块。
- 同一轮针对当前 PID 请求 34 个精确计数路径，主显示适配器 17 项有值，其他 17 项未取得读数。滚动区间约 1.579 秒，最忙 3D 引擎 0.898%。两个 DXGI 事件流都只记录到不可见状态。事件和缓冲区丢失均为 0，停止后按本次唯一名称查询返回 4201。未进行可见桌面试验，调试结果不能当作 Release 性能。
- 后续增加强制匹配单个主进程、校验任务栏标志、禁用不匹配的旧版和候选回执、验证显示变化、补记每块显卡覆盖数等检查。10 项纯内存测试覆盖输入中断、前台变化、进程归属、读图拒绝、回执绑定、显示结构和 GPU 计数边界。当前脚本变动后，旧调试回执不能重复用于可见模式。

### 离线复核

`audit_present.py` 仅读取归档的控制数据、回执与滚动截图。它核对校准包、样本和显示模式，按临时会话核验 Job 进程、状态计数、停止后的查询结果、丢失样本和 API 起止数。间隔来自同一次运行、同一 PID、同一事件、同一交换链与同一结果组。不会跨启动补间隔，也不把两个 API 的数量相加。脚本还检查私有预检回执中的窗口样式、单进程和 GPU 计数归属，不会将历史回执作为当前脚本的可见模式许可。由于原始 ETL 已清理，无法再从原始事件独立解码或还原交换链指针。

```powershell
$root = "evidence/baseline/ab6"
python -B -X utf8 scripts/native-bench/test_presents.py
python -B -X utf8 scripts/native-bench/test_passive.py
python -B -X utf8 scripts/native-bench/verify.py --release evidence/baseline --paired "$root/ui-01/paired.json"
python -B -X utf8 scripts/native-bench/audit_present.py --paired "$root/ui-01/paired.json" --presents "$root/dxgi-01/presents.json" --private "$root/passive-01/passive.json"
```

本机最初通过 9 项跟踪测试和 10 项预检测试。加强保护后离线复跑，9 项跟踪和 15 项预检测试均通过。ab6 的七个会话均确认停止，均未观测到非测试 `S_OK`。本轮未启动活动桌面窗口。

## ab7 的独立私有预检

2026-12-29，144 DPI 的独立桌面窗口，目标信号 159.975 Hz。该批核对了 26 项文件摘要、发行物、十万项 ZIP 和对应构建的空闲 GPU 计数。滚轮消息只发给这次的禁用窗口。共投递 240 次，UIA 首行由 A001 变为 B000378。会话只含已验证的单个 PID，停止后查询确认结束。全部保留调用为 DXGI_STATUS_OCCLUDED，未启动活动桌面模式。

本地记录为 `evidence/baseline/ab7/passive-01/passive.json`，SHA-256 为 `6357a89774749f1e4e4ad93827217c3d080724952502a773e934cd0942fdbde4`。同版本 GPU 依据为 `evidence/baseline/ab7/gui-02-large/run.json`。独立审计见 `passive-01/validation.log`。调用间隔和发送间隔见 [ab7 同机复测](ab7-performance.md#十万项被动滚动预检)。该批只验证私有预检路径。后续独立会话检查因空闲不足 15 分钟停止，未启动活动窗口。打包脚本随后变更，旧回执只供历史复核。替换程序、脚本或显示环境后必须重新预检。

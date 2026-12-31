# 0.18.0 与原生便携版的启动和 CLI 对照

本方法沿用[原版基线](baseline.md)的两个测量驱动。每批预先固定新版构建清单、旧版发布物、运行时、输入样本、驱动与观察器。独立脚本负责预检和复核，不负责启动应用。原生版之间的[工作台配对](ab9-native-pairs.md)和[活动桌面滚动](ab8-performance.md)有各自的测量边界，不能混入本批。

## 固定条件

- 仅接受本地可信的 x64 便携版。在同一工作树的 evidence/baseline 中校验 0.18.0 ZIP、清单与每个解包文件。新版在 dist 下，核对独立保留的 build.json 摘要、起止提交、一致的目标与编译标志、无复用构建声明、三个 PE 的来源和全部便携版文件。两套 runtime 的路径和字节必须一致。此项校验不证明发布者身份。
- 已校准主屏为横向 3840×2160、160 Hz，实窗为 144 DPI。工作台客户区调整为 1650×1200。预检检查当前机器、空闲条件、旧版互斥量及测试临时目录。复核时比较每份原始回执的整机与显示配置，并核对实际窗口。快捷任务不调整尺寸，允许发布后进程直接退出。
- GUI 仅使用受控的私有 Win32 Desktop，进程挂起后加入独立 Job。无全局输入、无 CDP 或 UIA 探针、无真实外壳操作。快捷使用 --quick-extract-keep，逐一核对临时目录 121 项的文件名和字节，进程退出后重验。原始归档摘要也必须保持一致。只生成普通文件，禁止特殊文件系统边界、备用数据流写入和事务测试。
- 每个 GUI 场景先做两次校准，再测十轮。每轮从两端各自全新的独立配置开始，然后各复用一次该轮配置。两阶段先后顺序相反，每一阶段各有五轮旧版先跑和五轮新版先跑。总计 168 次进程启动，其中 8 次校准不计时。配置隔离来自驱动的目录构造与标记检查，临时数据退出后清理。原始回执无法证明每次复用了哪些磁盘缓存。没有重启系统或清空 OS 缓存，不能称为整机冷启动。
- CLI 固定 small 和 mixed 两组普通文件，各测 ZIP、7z。每种归档十对，交替先后，每次创建、测试、解压共 240 次计时。每个版本在本批采用各自的独立配置。校验和解压都读取同一份旧版生成的归档。程序退出后另行核对内容，ZIP 用独立读取器，7z 用本轮工具回读。保留校验失败和输出字节差异。
- 预留约 18 分钟，不同时编译、跑回归、录屏或改变显示设置。观察器每秒读取指定编译工具的进程名、PID 和创建时间，另有驱动内的边界或采样检查。短暂编译和未被观察的其他负载仍可能存在。不暂停外部进程。

## 执行

在重构工作树根目录使用 PowerShell。首次保留旧版时按[基线流程](baseline.md)准备文件。每批换用全新运行名和已有的独立普通临时目录。下面给出第九版的固定值，换用新版时需先独立确认包和清单。预检成功后立即保存终端打印的 plan 摘要。

~~~powershell
$env:TEMP = $env:TMP = $env:TMPDIR = (Resolve-Path 'evidence/local-20261229-1518').Path
$bench = 'scripts/native-bench'
$run = 'ab9-classic-01'
$out = "evidence/baseline/$run"
$old = 'evidence/baseline/release'
$new = 'dist/ab-workbench-9/qing-zip-0.19.0-dev.1-portable'
$pin = '83351e3c3ab60d2bcf3d00153801b61dae2a01829d698ef4bc2af29a20ad1d1d'
$common = @('--run', $run, '--candidate', "$new/qing-zip.exe", '--pin', $pin)
python -B -X utf8 "$bench/test_classic_compare.py"
python -B -X utf8 "$bench/classic_compare.py" --prepare @common
~~~

在两个独立终端同步运行以下观察器，各自看到 begin 后才开始测量。会话脚本每秒只读当前 Windows 会话的锁定标志，0 表示锁定，1 表示解锁。它不切换、激活或解锁桌面。

~~~powershell
& 'scripts/native-bench/observe_compilers.ps1' -Run 'ab9-classic-01' -Seconds 1500
python -B -X utf8 scripts/native-bench/classic_session.py --run ab9-classic-01 --seconds 1500
~~~

在锁定会话中，先在独立目录检查一次 121 项归档。核对双方校准和首屏图、窗口尺寸、时间戳、条目总数与进程退出。诊断不计入正式样本。

~~~powershell
python -B -X utf8 "$bench/benchmark.py" --baseline "$old/qing-zip.exe" --candidate "$new/qing-zip.exe" --out "$out/gui-ready-01" --cases archive --rounds 1 --client 1650 1200 --idle 3 --settle 2 --calibration 5 --home-actions
python -B -X utf8 "$bench/verify.py" --release evidence/baseline --gui "$out/gui-ready-01/run.json" --counts --strict
~~~

回到原终端，按固定顺序运行。保留每个场景的回执和失败信息。发现隔离失效、窗口冲突或已有实例时停止后续启动。普通测量失败可以继续与其独立的后续场景。

~~~powershell
foreach ($case in @('home', 'archive', 'large', 'quick')) {
    python -B -X utf8 "$bench/benchmark.py" --baseline "$old/qing-zip.exe" --candidate "$new/qing-zip.exe" --out "$out/gui-01-$case" --cases $case --rounds 10 --client 1650 1200 --idle 3 --settle 2 --calibration 5 --home-actions
    if ($LASTEXITCODE -ne 0) { throw "Check $case before resuming" }
}
python -B -X utf8 "$bench/throughput.py" --baseline "$old/obz.exe" --candidate "$new/obz.exe" --out "$out/cli-01" --rounds 10
New-Item -ItemType File -Path "$out/concluded.txt"
~~~

任何阶段提前结束也要创建空的 concluded.txt。两份观察器均返回 end 且应用和工作进程退出后释放机器。使用预检时记录的摘要，核对受测构建与脚本未变化。首次复核只写一次 diagnostics.json。重复复核时传入第一次输出的摘要，逐字节核对结果。回执未全部通过时仍会写出可独立复核的场景和错误信息。

~~~powershell
$plan = '<预检输出的 SHA-256>'
python -B -X utf8 "$bench/classic_compare.py" --audit @common --plan-sha256 $plan --strict
$review = '<首次审计输出的 SHA-256>'
python -B -X utf8 "$bench/classic_compare.py" --audit @common --plan-sha256 $plan --strict --recheck $review
~~~

若需复测，另用全新运行名，在预检后加 --cases large 等明确的场景列表。仅执行相应测量，保持顺序和十对规模。原批次失败、未覆盖部分及污染轮继续单列，不能跨批次拼成一组。

## 解释与复核

1. 首次 HWND、调整客户区完成、PrintWindow 首次匹配、快捷输出出现和完成内容校验分别计时。主页检查两端的打开与创建按钮，归档检查行标签区域。每个角色用自己的校准图，灰度平均差要求低于 0.7。回执将差值舍入至四位，复核同时重算保存像素。人工检查校准图和首张命中图仍是必要步骤。
2. 每次探测先取图并记录观察时间，再算图差与整次探测开销。首次探测就成功时没有上一张未命中图，间隔字段为空。探测开销包含记录时间后的计算，不能直接从观测时刻倒推出精确起点。以上端点都不能证明物理显示、输入延迟或刷新率。
3. 另取归档计数区域，灰度 ≤190 的像素为字形，交并比要求 ≥0.99。保留每张截图摘要、交集、并集、差异像素数和区域内相对矩形。计数失败不改变行匹配阈值，也不丢弃该轮。
4. GUI 空闲样本覆盖进程树，原始 Job 计数差、进程身份、内存和 GPU 引擎计数均复算。总工作集可能重复计算共享页面。GPU 使用匹配 PID 的最忙引擎，缺失或成员不稳定时不替换为零。
5. CLI 时间覆盖创建进程到进程退出，包含 Job 和采样器准备。ResumeThread 之前的阶段可单独分解，恢复后包含调度、初始化和业务执行。首次内存采样不代表代码开始执行。每 25 毫秒的工作集快照可遗漏短命子进程，另列内核 Job 累计进程数和提交峰值。系统 CPU 含其他活动。没有计量 CLI 单独 GPU 负载。
6. 分布给出中位数、最近秩 P95、P99 与最大值。十个样本的 P95 和 P99 都落在最大值。配对差为新版减旧版，同时列出各方向次数和两种先后顺序的差值。全量结果保留所有有效原始值。单列的敏感性分析以完整轮为单位排除编译重叠、观察缺失或字形及产物差异。校准污染、场景准备期间污染或整次观察未覆盖都会使场景失去严格资格，剩下的子集不能替代整次合格复测。

7. 每次工序覆盖前后邻近的会话观察点。缺少头尾观察、单次间隔超过 2.5 秒或场景内标志改变会留警告。不同场景锁定状态不一致也会使整批严格复核失败。需要分层单列，不能合并两种会话的测量。锁定会话中的截图只能描述私有桌面的离屏内容。

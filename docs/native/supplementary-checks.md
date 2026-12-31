# 专项复跑与证据边界

[第 21 轮的实测记录](ab-workbench-21.md)和[性能记录](ab21-classic-performance.md)使用同一份 x64 便携程序。专项脚本在该版本打包之后整理，保存在后续测试提交。它们不改变程序、安装包或已签入的 602 项清单。复查原清单时使用制作发布物的提交和原版工具。不要替换旧回执目录里的文件。

## 环境

先按[基线准备](baseline.md)核对 0.18.0 的原始发布物、运行时与专用测试依赖，准备 `evidence/baseline/release`。按[构建记录](ab-workbench-21.md)核对新包。以下命令在项目根目录的独立 PowerShell 7 会话中依次执行。使用可信的本地程序和全部配套文件。使用新构建时，路径和两个摘要改成经过独立复核的值。脚本仅用于本机已受信的程序。独立桌面不提供恶意程序隔离。

```powershell
$ErrorActionPreference = 'Stop'
$bench = 'scripts/native-bench'
$root = 'dist/ab-workbench-21'
$exe = "$root/qing-zip-0.20.0-portable/qing-zip.exe"
$pin = '70b423730887f03d04c9db6c4208dfd63df0fb028b084706406424566245d9b7'
$gui = '1d9e1ce78d23d78139973bb5362b07fc04868f337f24496c30325aaf18957384'
if ((Get-FileHash -LiteralPath "$root/build.json").Hash -ne $pin -or
    (Get-FileHash -LiteralPath $exe).Hash -ne $gui) { throw '检查输入' }
$evidence = Get-Item -LiteralPath 'evidence'
if ($evidence.Attributes -band [IO.FileAttributes]::ReparsePoint) { throw '使用普通本地目录' }
$id = 'extra-' + [guid]::NewGuid().ToString('N')
$scratch = New-Item -ItemType Directory -Path "evidence/$id-temp"
$env:TEMP = $env:TMP = $env:TMPDIR = $scratch.FullName
$env:PYTHONDONTWRITEBYTECODE = '1'
$env:QING_ZIP_BENCH_PRIVATE_TEXT_SHA256 = $null
$env:QING_ZIP_BENCH_PRIVATE_TEXT = $null
$env:QING_ZIP_ISOLATED = $null
```

## 原生实窗

每个脚本顺序运行自己的用例，测试资料只来自脚本生成的临时目录。运行后核对完整回执与 PNG。脚本失败时先保留现场和 `case.json`。重跑时换新的编号。末项需要两台显示器。缺少条件时单列为未测。

```powershell
$groups = @(
    'workbench_sync_review', 'workbench_directory_review',
    'workbench_runtime_modules', 'workbench_window_restore',
    'workbench_extract_recheck', 'workbench_vault_consent',
    'workbench_rev_incomplete', 'workbench_legacy_fields',
    'workbench_unknown_properties', 'workbench_monitors'
)
foreach ($group in $groups) {
    $result = "workbench/$id-$group"
    python -B -X utf8 "$bench/$group.py" --exe $exe --out "evidence/$result"
    if ($LASTEXITCODE) { throw "运行失败 $group" }
    python -B -X utf8 "$bench/audit_workbench.py" --pixels $result
    if ($LASTEXITCODE) { throw "回执复查失败 $group" }
}
```

- `sync_review` 除原有五项外，另核对选中状态稳定后回车。确认过的内容和文件版本也在退出后验证。目录轮换在 `directory_review`，只更换本轮新建的 ZIP。
- `runtime_modules` 只读测试作业的四个时点。`window_restore`、`monitors` 只移动、调整或关闭该次作业内的窗口，不修改显示模式。
- `extract_recheck` 验证损坏后刷新和深度重试限额。`rev_incomplete` 处理自制的分卷与恢复卷。`unknown_properties` 从未压缩长度为零和非零的两个 GZIP 样本读取属性。
- `vault_consent` 只使用本次测试生成并明确提供的值，检查失败后和未用到时的保存状态。`legacy_fields` 仅向自制旧版库写入测试值，启动原生程序后复核旧库、偏好和重启行为。它补充了 `workbench_upgrade` 中的旧版实际控件操作。

## 归档互读

在已安装独立 7-Zip、系统自带 tar 可用时运行。先确认 `$seven` 指向可信的 7z.exe 和同目录 DLL。此处不运行解出的内容。成功还要求 `receipt.json` 中 `complete` 为真、27 组全部通过、首尾工具与清单绑定一致。分别查看工具返回码和成员内容检查。

```powershell
$seven = Join-Path $env:ProgramFiles '7-Zip/7z.exe'
python -B -X utf8 "$bench/ordinary_interop.py" --release evidence/baseline --candidate $exe --pin $pin --seven $seven --out "evidence/$id-interop"
if ($LASTEXITCODE) { throw '归档互读失败' }
```

## 无障碍树中第一次读到首行

停止其他本仓库的测量与编译，保持同一 Windows 会话状态。记录每组 `names.json`、旧新包绑定、前后编译检查、显示尺寸、进程树和预热及首轮的四张 PNG。计时从发起进程开始，到 Windows UI Automation 首次能读到指定文件名为止。检查读到的矩形和进程归属，160 ms 后还需读到同一项。校准与首轮延后取图，取图在该次命中计时之外。正式报告另用[会话和编译观察](classic-comparison.md)包围每组测量。

```powershell
foreach ($scene in @('archive', 'large', 'spaced')) {
    $case = if ($scene -eq 'archive') { 'archive' } else { 'large' }
    $rounds = if ($scene -eq 'large') { 20 } else { 10 }
    $gap = if ($scene -eq 'spaced') { 1000 } else { 0 }
    python -B -X utf8 "$bench/accessible_first_row.py" --release evidence/baseline --candidate $exe --pin $pin --case $case --role both --rounds $rounds --gap-ms $gap --out "evidence/$id-names-$scene"
    if ($LASTEXITCODE) { throw "读取文件名失败 $scene" }
}
```

独立复算时排除轮次 0，保留所有正式样本。逐轮两端的运行次序交替。先按每次发起到读数结束计算时长，再按配对轮次相减。初次即读到时下界为零，否则保守取前一次查询的开始值。两个区间重叠时不作先后断言。连接可访问对象和窗口呈现是不同的事件。原第 03 组取图前没有追加 850 ms 等待，第 05 组开始增加该等待，第 06 组支持相邻两次启动间隔一秒。本页给出整理后的脚本。原始版本各自的脚本摘要随回执记录。

可用同一批的已审计交互回执，再测按名称倒序、打开菜单与首次解压对话框、搜索和清空。只接受对应显示尺寸、144 DPI 及本轮逐项核对的点击坐标，重新布局后应重新校准。脚本只读取列表和弹窗，按 Esc 退回，不提交解压。先执行[两端交互和联合审计](baseline.md)，用独立核对的回执摘要。第 21 轮用以下参数。

```powershell
$paired = 'evidence/baseline/ab21-paired-01/ui/paired.json'
$calibration = '944c4b06482a702ebdf945e42bf61637a949849d7cfe75a3e8c5a518a3eacb8f'
foreach ($scene in @('large', 'archive')) {
    python -B -X utf8 "$bench/accessible_first_row.py" --release evidence/baseline --candidate $exe --pin $pin --case $scene --role both --rounds 10 --paired $paired --paired-sha256 $calibration --out "evidence/$id-actions-$scene"
    if ($LASTEXITCODE) { throw "交互观察失败 $scene" }
}
```

### 长空闲复测

`idle_audit.py` 的首页和十万项参照为先前人工核对的 `evidence/baseline/ab21-classic-02` 四张校准图。两张旧版参考摘要与第 11 轮一致，第 21 轮更新原生首页和状态栏图像，逐张核对固定摘要。原有计数文字和交并比判定不变。缺少参考图时先按[实机协议](classic-comparison.md)进行独立校准并审阅，不能使用当次空闲样本作为自己的参照。

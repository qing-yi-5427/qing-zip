# 旧版和原生版的私有窗口录像

这组录像用于复核页面、控件、过渡与状态变化。两版分别在新建且未切到前台的 Windows 桌面中运行。每次只启动已核对的一个版本，窗口消息限定于该进程及其 Job 内的 WebView2 子窗口。使用同一份自制归档、相同客户区尺寸、显示设备、DPI、系统显示模式和操作时间表。

不访问当前桌面图像、系统指针、全局键盘、麦克风或扬声器。不启动安装程序，不注册系统集成。`PrintWindow` 在离屏窗口取图会影响调度与合成，录像无法测量真实显示器呈现、物理输入延迟或应用帧率。相关限制见[呈现测量边界](frame-measurement.md)。

## 准备和复跑

先依照[基准说明](baseline.md)取得已校验的 0.18.0 便携版和同一原生 x64 Release 的 `paired.json`、全部校准和重放截图、`build.json`。只用本地可信的构建、校准回执和工具。需要 Pillow、pywin32、websockets 以及带 libx264 的 FFmpeg 和 FFprobe。本轮离线编码测试使用 FFmpeg 7.1.1。可用 `--ffmpeg-dir` 明确指定工具目录。工具仅供验收，不打入应用。

`record_pair.py` 默认只做预检。以下为 ab3 的命令。更换候选时同步更换便携目录、配对回执与输出目录。`--case archive` 是 121 项普通归档，`--case large` 是十万项归档。运行记录可保留本机测试路径，只供本地验收。

```powershell
$parameters = @(
    '--release', 'evidence/baseline',
    '--candidate', 'dist/ab-workbench-3/qing-zip-0.19.0-dev.1-portable/qing-zip.exe',
    '--paired', 'evidence/baseline/ab3/ui-01/paired.json',
    '--case', 'large'
)
python -X utf8 scripts/native-bench/record_pair.py @parameters
```

确认没有其他 qing-zip 实例或并发验收，且有足够的临时空间后，显式指定 `--record` 和尚不存在的新目录。若已有实例，保留该进程，推迟验收。`--verify` 只做离线检查，重新核对身份、配对场景、采样映射、时间、视频和本地说明。

```powershell
python -X utf8 scripts/native-bench/record_pair.py @parameters --record evidence/baseline/ab3/video-repeat
python -X utf8 scripts/native-bench/record_pair.py @parameters --verify evidence/baseline/ab3/video-repeat/recording.json
```

## 画面来源与判定

1. 先重算旧版固定 ZIP、解包文件和候选 `build.json` 对应程序与运行时摘要。检查 `paired.json` 的每次运行、截图、语义状态、像素阈值和输入序列。离线预检失败、调试包、换机或换了一份程序都停止。
2. 配置、浏览器资料、进程工作目录和 PNG 暂存使用单独的临时目录。合成 ZIP 放在 `--release` 指定的证据根目录下单独新建的临时子目录，避免解压弹窗带出 Windows 临时目录中的账户名。旧版解包目录保持只读。两次退出后核对源包摘要，结束后移除临时数据。
3. 每个进程在恢复主线程前加入独立 Job。核对 Win32 桌面名、PID、Job 成员、窗口所属进程、类名和几何信息。只取这一个窗口的图像，剔除非客户区和四周 6 个逻辑像素，必要时再去掉最右或最下 1 个像素以符合编码要求。ab3 首次试录采用 12 个逻辑像素，会切到状态栏最下缘。窗口变化、黑帧和意外进程退出均中止，不退回到桌面截图。
4. 在列表校准成功后开始，依次显示初始内容、名称倒序、解压菜单、普通解压弹窗、取消、设置、工具箱、返回归档、聚焦搜索、搜索单个结果、清空、浅色、深色。每个场景一秒。输入只含已核对的客户区点击、Esc 与固定检索串。没有提交解压、真实拖放或修改系统设置。为保持画幅，缩放过程仍在独立交互基准核对。
5. 对照校准时的改变区域、全画面差异和搜索结果文字验证每个场景第 320 毫秒送入视频的图像。该时刻与原校准等待的 250 毫秒接近，可以在延迟的悬停提示出现前检查菜单。保留之后的状态，另行验证整秒末帧。记录每次取图完成时间、开销、实际操作派发时间和 PNG 摘要。采样间隔超过 250 毫秒或动作派发晚于计划 150 毫秒时判失败。错过一次取图时不会补发输入。
6. 所有被测窗口及其子进程正常退出后，按每个回放时刻最近一次已完成的 PNG 编码，不插值。每秒 25 个回放时刻，13 秒共 325 个时刻。通过 FFprobe 验证完整解码、H.264 单视频流、尺寸、时长、帧数以及没有音频。对三段视频逐秒解码最后一帧，左右分别按 272×192 灰度与对应校准图的客户区比对。平均绝对差上限为 5 个灰度值，仅作错序和明显画面错误检查。发布前仍应逐场景人工复核实际录像和原图。

## 合成缓慢时的布局采样

默认连续模式保持上述 320 ms 校验点、最大间隔及动作派发检查。测试目录末段按配对脚本使用相同的命名前缀与随机长度，减少解压预估路径在临界宽度换行造成的差异。两次都应保留真实路径字符，不能遮挡文字后再校验。

可在原参数后增加 `--sampled`，单独生成低频布局录像。预检、录制和复核时使用同一种模式，各批使用不同的空输出目录。每次仍验证两版来源、归档、场景、进程退出、静音视频和逐场景解码误差。

```powershell
python -B -X utf8 scripts/native-bench/record_pair.py @parameters --sampled
python -B -X utf8 scripts/native-bench/record_pair.py @parameters --sampled --record evidence/baseline/ab3/video-sampled
python -B -X utf8 scripts/native-bench/record_pair.py @parameters --sampled --verify evidence/baseline/ab3/video-sampled/recording.json
```

每秒计划取三张，分别从 0、320 和 640 ms 发起。首张完成时开始计时，后续每张须在自己的 320 ms 窗口内完成。逐秒在 960 ms 核对最近可用的画面。13 个场景各侧共 39 张实采图，回放沿用最近已完成的图像，时间基准仍为 25 Hz。低频回放不能替代连续模式的验证或用于判断流畅度。[同一构建的首批采样](ab22-early-interaction.md)和[后续连续录像](ab22-interaction.md)分别列出失败、重测和复核摘要。

## 留存

`recording.md` 提供左右对照、单独录像、时间和文件摘要。`side-by-side.mp4` 左侧为 0.18.0，右侧为候选，`baseline.mp4` 与 `candidate.mp4` 保留各自客户区内部的原始像素尺寸。`recording.json` 含中间采样时间和摘要、每个回放时刻对应的实际采样编号、视频摘要、解码比对误差和完整性标记。只认可 `complete=true` 且通过 `--verify` 的结果。中断的记录用于定位问题，不能当作通过。

合成回归不启动应用或访问真实桌面。系统未安装 FFmpeg 时仅跳过编解码项，不能据此认定录像链路通过。

```powershell
Push-Location scripts/native-bench
try { python -X utf8 -m unittest -v test_record } finally { Pop-Location }
```

## ab5 菜单校准失败

2026-12-29，旧版仍为 0.18.0 x64，原生版为 `9a8b026` 的 Release ab5。原生程序 SHA-256 为 `fd744b367525b0fc57ddae66d48894d9e5b18459522c0957ace54808f73c4f36`。三份 `paired.json` 均记录 `complete=false`，未继续录像或作为性能样本使用。原始图片位于各自回执同目录。

| evidence/baseline/ab5 下的目录 | 未通过场景 | 客户区物理像素 | paired.json SHA-256 |
| --- | --- | --- | --- |
| ui-01 | 121 项归档 | 1650 × 1200 | c1ea6300be8f51b24be63d123c5c48b385542b84eda458bf2b4f6d1e0437f90d |
| ui-02 | 十万项归档 | 1650 × 1200 | 51efca05be81924f2376ebd7ed8f5bc7b8b827c39982ee1f64b64b785e8e40bf |
| ui-03 | 十万项归档 | 1680 × 1170 | 22373fe9c6d04e59c2784caec1df3a07897f6ae62eafc7aab91f4d605f11f7ee |

三次 `candidate-00-sort_desc` 和 `candidate-01-sort_desc` 的像素均逐一相等。随后菜单重放超时。对原始的 `candidate-00-extract_menu` 和 `candidate-01-timeout-extract_menu` 按 `transition.py` 复算，在校准变化区域内测得的差异比均为 0.23410，超过上限 0.15。

仅为定位原因，取原始窗口截图宽度 W，以左上角为原点，对 [W−424, W−35) × [147, 480) 的 389 × 333 个像素比较 8 位灰度差。三次未移位时的平均绝对差均为 10.95188。在正负两像素搜索范围内，重放区域向左、向上各取前一像素时最小，均为 1.38704。`ui-01` 的十万项场景在同一宽度通过，未移位时误差为 0。现象符合菜单内容偶发向左上偏移一个物理像素。差异分析只读像素，原图和校准阈值不变。下一轮应同时核对普通归档和十万项归档。

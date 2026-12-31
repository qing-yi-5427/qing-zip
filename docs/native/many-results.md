# 多项创建结果与同名预览复核

2026-12-30，Windows x64，主显示器 3840 × 2160、144 DPI、160 Hz。每例使用单独的 Win32 私有桌面、配置、临时目录和进程树。截图只取自本例拥有的窗口。此处没有测量桌面实际呈现或帧率。

## 首包与修复复验

| 场景 | 0.20.0 首包 Release `60d4c1f` | 修复后 Debug `202eed7` |
| --- | --- | --- |
| C09 分别创建 | 13 包均通过默认检查，末包重新检查通过 | 一致 |
| C09 运行中取消 | 19 项中前 2 包通过，第 3 项已取消创建，后 16 项未开始 | 一致 |
| E03 只读同名预览 | 13 项均出现 2 个 U+FFFD，失败 | 13 项均按四行显示，通过 |

首包只通过前两例。修复后的 Debug 通过三例，仍需用含修复的 Release 重测。两个批次都用提交 `2d9277e` 中的脚本。两批各 3 个进程均正常退出，无遗留子进程。分别核对了检查点、22 张 PNG 的哈希与非空像素。首包的失败记录保留，不能计入全绿批次。

直接对比 `conflicts/row-07.png` 和对应 UI Automation 名称。首包在目标路径后、包内时间后各有一个替代字符，列表副标题末端也可见乱码。修复后，列表只显示首行摘要，所选条目的完整说明依次显示 `07.txt`、文件重名及完整路径、包内 47 B 及时间、已有 97 B 及时间。修复将结构化报告与文件名区分开，仍按字段处理不应显示的控制字符。两批历史详情逐项离线回查，首包四行合规 0/13，Debug 合规 13/13。后续脚本直接按新建 ZIP 中的时间、现有文件修改时间、各自大小和完整路径构造期望值，连同行序与分隔符逐字核对。

### 本地证据

路径相对于 `evidence/workbench/`。每一批使用自己的 `plan.json`、逐例 `case.json`、截图和汇总 `workbench.json`。下表为 SHA-256。

| 目录 | qing-zip.exe | workbench.json |
| --- | --- | --- |
| `v20-rows-before-workbench_many_results` | `ddf42ba29748c6c0a625f959e9e307257fdc2b3028faec68ba2f9f4b1af3d54d` | `0364261f3540ace3e8a63383a16df9ebf05b50f8e42cd53a4a5b6bff2e1133c7` |
| `v20-rows-after-workbench_many_results` | `707d7da4775251203a15cff7e33ad378b98d41bed5b040d293cb4dcb733b47a5` | `ae3eefbbb639189d917553d1df8db96ffb561a13c106f6d0850a67c4da66c224` |

## 文件名实际绘制

改成并排列出包内和已有文件的大小、时间后，旧脚本曾给出三例通过的回执。人工检查第七项发现 02.txt 到 07.txt 在左栏都绘制成了省略号。UI Automation 暴露的文件名和四行详情却完全正确。此批次存在可见缺陷，不计入视觉验收。改用实际字体宽度计算可显示的文件名后，再次复跑。

每批独立读取三张 `conflicts/row-01.png`、`row-07.png`、`row-13.png`，每张六行。表中墨迹宽高以逻辑像素计，面积和差异以平方逻辑像素计。宽度为所有可见行的范围，其余列取最小值。

| Debug 证据目录前缀 | 墨迹宽度 | 高度 | 面积 | 任意两行的差异 | 结论 |
| --- | --- | ---: | ---: | ---: | --- |
| `v20-rows-after`，改为并排前 | 33.33–34.00 | 10.00 | 102.22 | 12.44 | 三帧通过 |
| `v20-fine-rows-01`，并排初版 | 9.33 | 1.33 | 7.11 | 0.00 | 三帧均失败 |
| `v20-fine-rows-02`，修复后 | 33.33–34.00 | 10.00 | 102.22 | 12.44 | 三帧通过 |

- 新回执按该窗口客户区原点将 UI Automation 行框换算为窗口截图坐标。检查六个相邻行框、选中项、底部按钮和明细。在每行左上角向右 6 至 69、向下 3 至 23 个逻辑像素的区域内检查文件名，避开副标题和数据列。每个区域取最常见颜色为背景，任一 RGB 通道与背景相差至少 72 的像素计入墨迹。
- 对本组固定名称 `01.txt` 至 `13.txt`，每行宽度须至少 24、高度至少 7、面积至少 40。墨迹按左上角对齐后，任意两行像素集合的对称差面积须至少 3。各帧原始边界和统计保留在 `layout`。这些阈值用于发现空白、过度截断或重复占位符。它们不能识别文字内容，也不能推广为各种名称与字体的通用阈值。
- 历史截图没有保存行框，以下坐标仅适用于这三批已核实的 1642 × 1513、144 DPI 图。复核只读取原始 PNG 和摘要，不改写图像。

```powershell
@'
from pathlib import Path
from hashlib import sha256
import json, sys
sys.path.insert(0, "scripts/native-bench")
from workbench_many_results import filename_pixels
boxes = [(343, 520+i*69, 1300, 589+i*69) for i in range(6)]
for run, good in (("v20-rows-after", True), ("v20-fine-rows-01", False), ("v20-fine-rows-02", True)):
    base = Path(f"evidence/workbench/{run}-workbench_many_results")
    record = json.loads((base/"workbench.json").read_bytes())
    shots = record["cases"]["conflicts"]["runs"][0]["captures"]
    for name in ("row-01.png", "row-07.png", "row-13.png"):
        file = base/"conflicts"/name
        assert sha256(file.read_bytes()).hexdigest() == next(s["sha256"] for s in shots if s["image"] == name)
        result = filename_pixels(file, boxes, 144)
        print(run, name, result)
        assert result["passed"] is good
'@ | python -B -X utf8 -
```

## 并排复核与窄窗

同一工作树随后使用 Debug 运行 `v20-route-02-workbench_many_results` 五个用例。逐例检查点、进程退出、36 张 PNG 的摘要与非空像素均通过独立审计。两组同名预览的 12 张带行框截图、共 72 个文件名采样全部通过，最小墨迹宽度 33.33、高度 10、面积 102.22、任意两行最小差异 12.44。对照 `narrow/row-07.png` 可以同时看到 02.txt 至 07.txt、两列大小与时间，以及第七项完整位置。

| 场景 | 请求客户区宽度 | 实测客户区宽度 | 实测行宽 | 判定 |
| --- | ---: | ---: | ---: | --- |
| 同名预览 | 520 | 720 | 629.33 | 达到主窗口最小宽度 |
| 同名预览 | 480 | 720 | 629.33 | 未继续缩小 |
| 分包计划 | 520 | 520 | 472 | 真正进入窄窗 |
| 分包计划 | 480 | 480 | 448 | 最小分包窗口仍能翻页和返回 |

以上宽度均为逻辑像素。工作台声明最小宽度 720，两次请求都受到钳制，**本次无法覆盖同名预览中小于 548 的紧凑分支**。未尝试绕开约束。分包计划使用独立窗口，只检查 13 项的计划，不提交创建。四帧中的取消和创建按钮均位于客户区内，水平间隔 15 个物理像素。长路径在行内会截断，选中后下方完整显示。退出计划后核实没有新归档或源文件变化。

取消用例本次观察到另一种终态。第一个 ZIP 检查通过，第二个 ZIP 标注“已创建，未完成检查”，后 17 项未开始。两个文件都保留，独立读回的 CRC 和字节均正确。这个结果证明程序区分已验证和未完成检查的产物，无法仅凭 UI 判断引擎处理到检查的哪个时刻。此前两批的“已取消创建”样本仍保留。

| `evidence/workbench/` 下的目录 | qing-zip.exe SHA-256 | workbench.json SHA-256 |
| --- | --- | --- |
| `v20-fine-rows-01-workbench_many_results` | `2b40c68a2b5fcf5c17be75290e6289a3fe8abf949694067f27f2d1c108dcde2b` | `f296a71ab01701628b5b810f7405b9d97791a1a322222c3ba06e7921350afaad` |
| `v20-fine-rows-02-workbench_many_results` | `245c7251f7a936180f960c33d481e693333c3774b69758d5d2c39b6843e2a72b` | `026d7472eaa874efcbb193e41051c6a69b3c53774283341709b38758dab03045` |
| `v20-route-02-workbench_many_results` | `b138d358af38db841d8ea9035e2185becdaf54041bbd93fc48b447d565dd8da7` | `aa6435942aaa5946551f413dcbef7d7eb67c005887e74dcd819a34637e43884c` |

## 复跑与判定

在重构工作树根目录使用已有的隔离临时目录，传入受测便携目录下的可执行文件和全新的证据子目录。下面的 PowerShell 命令假定已设置 `$exe`、`$tempRoot` 和本轮唯一的 `$name`。像素审计沿用上述显示环境的严格检查。

```powershell
$env:TEMP = $env:TMP = $env:TMPDIR = (Resolve-Path -LiteralPath $tempRoot).Path
python -B -X utf8 scripts/native-bench/workbench_many_results.py --exe $exe --out "evidence/workbench/$name" --cases created cancelled conflicts narrow compact
if ($LASTEXITCODE -ne 0) { throw "保留本轮回执，按失败处理" }
python -B -X utf8 scripts/native-bench/audit_workbench.py --pixels "workbench/$name"
```

- 创建完成、运行中取消和同名预览都从首页跨两次 Page Down，再 Page Up、End、Home，随后逐行下移。每页显示六行。每次检查列表项和**选中项**对应的完整说明，防止只看到邻行就误判选中。保存首项、第七项和末项截图。
- `created` 和 `cancelled` 只在空白临时目录中生成新的 ZIP。检查计划未提前写盘、首末项子详情及返回后的选择、关闭任务详情后重进的摘要和状态、可重试入口是否符合实际。正常组再选中末包触发内置完整性检查，核对路径。取消组观察到第二个输出后点击取消，要求同时存在已通过项和未开始项，允许取消落在项间、创建时或创建后检查时，不把全部完成记为取消成功。
- 对所有保留 ZIP 逐个独立检查文件名、CRC 和成员字节，核对目录中没有未报告项。对原始文件及任务结束后已形成的输出，比较文件标识、修改时间和 SHA-256。调试版截图 `cancelled/reopened.png` 可见已取消的任务状态、两项已通过、一项取消和后续未开始的行。
- `conflicts` 只点“查看同名文件”。先核对默认停止策略，返回后选“核对后替换，仅限本次”再预览，不点击解压或确认。预览不提供最终确认按钮。关闭重进后必须回到停止策略，检查持久化的同名策略、ZIP 及目标文件均未改变。

[迁移矩阵](parity.md) 中两项仍需保留未覆盖范围。C09 尚未精确控制取消时机，也没有触发检查失败、重载草稿、实际重试、打开新包或所在位置。E03 未提交同名写入，未核验最终提交前的版本变化、授权失效、父路径阻挡或目录类型冲突。未操作默认桌面、用户文件、外部软件、回收站或特殊文件系统边界。

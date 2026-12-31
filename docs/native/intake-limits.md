# 文件投递边界与最近记录

本页补充 [I02、I04、I06 的桌面验证](desktop-integration.md)。脚本为 `scripts/native-bench/workbench_intake_limits.py`。两次运行使用不同的程序和证据目录，只比较对应场景。

## 复核条件

指定此工作树 `evidence` 下已核实的普通临时目录。程序通过现有 `host.private_app` 在独立 Windows 桌面和 Job 中启动，每组新建带标记的用户数据目录。所有相对路径以本次进程的专用配置目录为准。重启仅复用同一用例自己的目录。每次检查正常退出、退出码、子进程清退和输入目录清单。清单摘要覆盖文件名、文件身份、修改时间、尺寸和内容。

```powershell
$env:TEMP = $env:TMP = $env:TMPDIR = (Resolve-Path -LiteralPath $Scratch).Path
python -B -X utf8 scripts/native-bench/workbench_intake_limits.py --exe $Candidate --out $NewCandidateEvidence --cases limits recent
python -B -X utf8 scripts/native-bench/workbench_intake_limits.py --exe $DropFixture --out $NewDropEvidence --cases mixed
```

`$Candidate` 是完整 x64 便携目录中的主程序。第二条仅接受 `build_drop_fixture.py` 生成的独立测试程序。测试会先核对对应的 GPUI 源码、补丁、测试模块、主程序和两份引擎。测试专用窗口在自己的线程中构造内存文件对象，调用 GPUI 已注册的投递目标。脚本只发阶段和坐标消息，不从外部发起系统拖放。不要向正式程序发送这一类消息。

每组的 `plan.json` 记录主程序摘要、显示配置和用例，子目录的 `case.json` 包含截图摘要和操作，`workbench.json` 汇总完成情况。中断、跳过或缺少最终回执的运行不能算作通过。

## 验收范围

| 项目 | 操作与判据 |
| --- | --- |
| I04 普通启动 | 首尾两个 ZIP 之间夹有 1,022 个同组、名称不同的普通小文件，扩展名为 `.rev`。分别传 1,025 个不同相对路径和移除最后一个额外 ZIP 后的 1,024 个路径。使用启动器相同的引号规则计算 UTF-16 长度，含结尾空字符不得超过 32,767。超量时提示整批拒绝，关闭提示后不应有标签或记录。合法边界时只取消同组来源的恢复表单，再核对两个 ZIP 标签及最近顺序。 |
| I06 最近记录 | 打开三份 ZIP。重启后右键移除中间项，先取消清空。再次重启核对仅余两条且顺序不变，然后确认清空。最后重启核对首页、最近页和配置。三份文件的内容和身份均应保留。 |
| I02 混合来源 | 普通文档、单层 ZIP 和内含 ZIP 的包按原顺序一次投递，只点一次“继续”。核对深度批次只有嵌套包，新建表单只有普通文档。关闭批量工具窗，取消新建，核对仅单层 ZIP 出现在标签和最近记录中。 |

恢复表单只用于检查分组与排队，不读取恢复数据或执行恢复。I04 没有同时打开上千个可浏览归档，也未验证真实文件关联和二次启动。I06 没有移动或回收文件。I02 只核对分派和取消后的浏览结果，未执行压缩或解压。所有操作都避开系统文件对话框、剪贴板、资源管理器和注册表写入。

## 2026-12-30 · 0.20.0 便携候选

在 `dist/ab-workbench-10` 的 x64 Release 上验证。主程序摘要与 `60d4c1f95fc283cb950bfc7adc65abdd4239d691` 构建回执一致。6 次启动均在 3840 × 2160、144 DPI、160 Hz 的私有桌面上正常退出，Job 中没有遗留子进程。复核了运行计划、2 份用例回执和 12 张截图摘要。这些运行只验证功能。

- I04 通过。1,025 项命令行含结尾空字符为 21,511 个 UTF-16 码元，显示“未打开本次选择，请分批重试”。关闭后首页无标签、无最近项。1,024 项为 21,497 个码元，取消同组表单后显示第二个 ZIP 中的 `last.txt`。标签顺序为首包、末包，历史顺序相反。
- I06 通过。初始顺序为 C、B、A。右键移除 B 后取消清空，重启仍为 C、A。确认清空后重启，首页和最近页均没有列出旧项，配置中记录为空。两组输入清单均保持不变。

| 核对项 | SHA-256 |
| --- | --- |
| `qing-zip.exe` | `ddf42ba29748c6c0a625f959e9e307257fdc2b3028faec68ba2f9f4b1af3d54d` |
| `evidence/workbench/v20-extra-workbench_intake_limits/workbench.json` | `e5704a7a8461d1fad65b05402d63df4ac20f055cd3e2c5ce316128a3f001e587` |
| `limits/case.json` | `d2ca2a89cc63de51a9bdc1352150a153c1136626ff570c9c6b3bdd3c03b0a98c` |
| `recent/case.json` | `08ebe99138cce2779dac0296e9e28828c056220dc43d3bd5b2097adefe23b237` |

## 2026-12-30 · 混合投递专用程序

使用 `build_drop_fixture.py --name ole-v20-01 --jobs 3` 离线构建独立 Debug 程序。构建开始于 `202eed7`，结束时为 `501d22e`，期间提交只涉及大列表记录与测试脚本。前后核验的 417 份程序和测试输入均未变化。相较上面的便携候选，这份测试程序已包含结构化说明文字调整及进程内 OLE 测试模块。测试程序不用于分发。编译日志保留了 qzip-rs 未使用代码、GPUI 数值类型和 proc-macro-error2 将来兼容性的警告。

| 核对项 | SHA-256 |
| --- | --- |
| 专用 `qing-zip.exe` | `271d10b92ac9e3475c30f9dfe42d837eba8913eaf5dba7958eefcd8276151df1` |
| `evidence/desktop/ole-v20-01/build.json` | `aeeea2d763ec024d70cbd778ccb87f8c8f95cafe6833c06fe6c66e275532c274` |
| `evidence/desktop/ole-v20-01/fixture.json` | `aca844d8b684f24d25018320375f03dc3d121390e68d0f4421eec8a5341e393e` |
| `evidence/workbench/v20-ole-01-workbench_intake_limits/workbench.json` | `a2076e1f2dfada04d8197652ef8e5aa0e2035b9839d3d1914ce5a1730f41f078` |
| `mixed/case.json` | `0c55a713a1f649aae765b5ac7e21d20f983bf34fcc3283ac986935dfe35c3711` |

I02 通过。进入、移动、放下各一次，均返回复制效果。只点击一次“继续”。深度解压窗口仅显示 `套件.zip`，新建窗口只有 `说明.txt`。关闭两份草稿后，工作台仅保留 `手册.zip`，显示 `首页.txt`，最近记录也只有该包。输入目录清单一致，进程正常退出。已复核 4 张截图摘要和用例回执。

验收后只清理 `qzip-gui/target/ole-v20-01/cargo-target` 的独立编译缓存，保留 `bin` 下的测试程序和清单、校验所需 GPUI 测试源码及运行证据。

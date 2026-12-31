# 原生 Release 私有工作台对照

这些脚本比较两份已验收来源的 x64 原生便携包。角色 `baseline` 在这组指较早的 GPUI 构建。0.18.0 的 Tauri 窗口没有相同的 UIA 直接子项和操作序列，不能拿 DOM 读取或不同语义的时间替代。与 0.18.0 的同场景窗口取图另见 [ab8 专项报告](ab8-performance.md)。

## 场景与终点

| 入口 | 生成样本 | 核对内容 |
| --- | --- | --- |
| `dialog_pairs.py --test projection` | 100,000 个普通文本条目 | 打开时出现首次正确预计位置。逐次确认完整路径，含 10 次单字符和 2 次短串，切换两次智能目录再取消，全程不创建目标 |
| `dialog_pairs.py --test album` | 100,000 个带序号的普通 PNG 条目 | 计数、连续首屏图名和首行焦点同时出现。计时后跳到最后一行复核，图片解码另由独立 `preview_album.py` 覆盖 |
| `workspace_pairs.py --test tree` | 50,000 个文本条目形成 100,000 个目录 | End 到末级、左移到父级、收折、Home、根收折、根展开。文件列表不跟随树焦点漂移，根视口和辅助信息恢复 |
| `workspace_pairs.py --test tabs` | 同一目录树、100,000 个中文文件名、普通 3 项包 | 预置末级收折、唯一搜索结果、普通列表。三个已加载标签按六个有向组合切换，各自对焦点、过滤状态、可见项和坐标做完整匹配 |
| `workspace_pairs.py --test parallel` | 同一中文列表，另有 8,700 与 7,200 个条目的普通 ZIP | 两个独立目标同时解压期间，倒序、搜索聚焦、唯一结果、清除和正序。正常退出后核对 15,900 个文件名与全部内容、输入摘要、无额外产出 |

每个进程都用全新的配置、非活动桌面和 Job。局部消息只投递到核对过的自有 HWND，取图仅用 PrintWindow。三包通过启动参数预载，任务组使用两份普通 ZIP 的全新副本，禁用外部编辑、转发、系统输入及回收动作。只运行可信构建和脚本自生成的普通样本，不涉及备用数据流写入、事务、特殊文件系统边界或关联设置。

### 如何读数

- 观察区间下界是最后一次未命中探针的开始时刻，一次命中时为零。上界是发送消息前至第一次完整命中读完的耗时，包含分派、调度、UIA 调用与读取间隔。保留每次原始读取、命令、时间与终态。该值不能推导物理按键延迟、帧间隔、合成或显示刷新。
- 预计位置的 Job CPU 时间从对话框和光标就位后开始，覆盖整段编辑及结束后 300 ms。相册从打开选择器之前到连续 240 ms Job 成员稳定后结束。两组内存快照在 CPU 采样区间外侧，记录根进程身份及原始计数。稳定成员不能证明后台线程已停止。
- 目录、标签及双任务沿用 ab8 私有交互的 `metrics.process_interval`。CPU、内存和按 PID 过滤的 GPU 引擎读数覆盖整段操作及检查。首次定位、备样与取图不计入。Job CPU 百分比按一个逻辑核计，进程树内存是两个端点的合计，峰值提交量覆盖整个进程寿命。只有各轮所有成员均有读数且引擎集合一致，才统计最忙引擎。未观测到的引擎不能记为零。
- 双任务要求 UIA 在每个动作命中时同时显示两项运行中，起止分别量到相同的两个包内工作进程，创建时间和 Job 成员一致，且两个进程写次数、写字节数在交互附近均增长。I/O 包含进程对管道等对象的写入，不能直接当作文件吞吐量。无法确认重叠时保留失败，不放宽条件。
- 每份包一次校准，不进入分布。正式轮次偶数交替先后。按动作报告中位数、最近秩 P95/P99、最大值、同轮后版减前版的原始差值、顺序分层和方向计数。每组十对时 P95 和 P99 同为最大值。不同长度的输入不合并为单键延迟。

## 运行和离线复核

在独立会话使用普通的可清理临时目录。保留经独立核实的两份 `build.json` 摘要，顺序与可执行程序一致。先启动 `observe_compilers.ps1`，测量期间停止本组编译、测试及其他窗口采集。读数结束后关闭观察器，再用其完整日志执行严格复核。

```powershell
$env:TEMP = $env:TMP = $env:TMPDIR = (Resolve-Path $scratch).Path
$script = "scripts/native-bench/workspace_pairs.py"
$scene = "tree"
python -B -X utf8 $script --test $scene --baseline $earlier --candidate $later --rounds 10 --pins $earlierSha $laterSha --out $fresh
python -B -X utf8 $script --audit "$fresh/$scene-pairs.json" --pins $earlierSha $laterSha --log $observerLog --strict
python -B -X utf8 -m unittest discover -s scripts/native-bench -p test_dialog_pairs.py
python -B -X utf8 -m unittest discover -s scripts/native-bench -p test_workspace_pairs.py
```

每个场景用新目录，`--rounds 1` 只作诊断。`--strict` 会拒绝未覆盖完整配对与校准、出现已知编译重叠或缺少可信构建摘要的回执。观察器按周期轮询，不能排除短于轮询间隔的干扰。严格审核成功仍需人工看图和解释实际场景。

保留原始计划、两份构建清单、逐轮 `case.json`、PNG、汇总及观察日志。核验时用测量对应的脚本版本，检查构建清单、源码摘要、SHA、指标复算、桌面与 Job 回收、窗口外框和客户区尺寸，避免把部分失败的批次重新标为成功。

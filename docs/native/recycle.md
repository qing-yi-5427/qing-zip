# 解压后回收与手动回收原包

E06、E07 及 D03 的回收部分为 **PARTIAL**。旧版基线为 `e3aa609`，核对过 `obz-gui/frontend/app.js` 的 `recycleBlockReason`、`syncRecycleOption` 和工作线程任务回执。新版的原包处理经过以下环节。

## 用户选择和保护边界

- 普通解压默认保留原包。“解压整包后回收原包…”明确重置为整包范围。收起完成选项仍显示已勾选的操作，固定页脚和无障碍名称同时指明回收。取消勾选后恢复普通按钮。回收选择不写入下次偏好。内层和分卷菜单不提供回收。只解压选区、跳过已有文件或存在同名歧义时不能提交回收。
- `jobs.rs` 和 `jobs/recycle.rs` 将单卷证明、解压时建立的清单、完成计数与最终回执对应。零文件、证据不全、跳过、发布错误、取消或不完整结果不交付原包。正常改名并完整写出可通过。回收失败不会丢弃解压回执。进入系统提交阶段才关闭取消入口。
- 手动操作显示审阅过的原包路径和对标签、最近记录的影响。确认时重查标签、版本和范围。后端在准备系统对象时持有句柄，放行前再次核对文件身份、版本及关联分卷。处理成功且原位置报告文件不存在后才更新标签和最近记录。访问被拒、结果不明或仍有文件都不能作为成功。
- `nested.rs` 中手动、普通及深度任务在最后交付前复核已登记的内层和外部编辑会话。登记和交付共用互斥锁。当前会话的浏览查询不需要等待系统回收结束。
- 普通解压若已开始系统提交而返回错误，显示结果未确认。深度解压按每个原包的身份分别报告已移入回收站、仍在原位置、无法确认。仅明确成功项参与关闭标签和清理最近记录。未确认时请核对原位置与回收站，程序不会改用永久删除。
- 隔离配置的确认入口会拒绝回收，`desktop::perform_recycle` 在 COM 初始化前另行拦截。以下实窗验收没有调用系统回收接口，没有打开或修改真实回收站。

## 2026-12-29 定向验证

工作主机 Windows x64，独立 GPUI 调试构建和临时文件，所有配置与实验数据均位于重构工作区。变更见 `a19fbeb`、`e0fcc5c`、`46e743b` 和本文同批提交的页脚与实窗脚本。

### 逻辑和普通文件前置检查

`evidence/desktop/logs/recycle-1518-03.log` 记录 10 项精确匹配测试通过，191 项未运行。使用离线 `cargo test --locked --offline --manifest-path qzip-gui/Cargo.toml --lib -j 2`，独立临时目录与目标目录，单线程，`--exact` 限于下列名称。共享执行清单仅增加其中的纯内存项。

```text
deep_extract::recycle::tests::mixed_results_only_claim_retention_for_the_original_identity
deep_extract::recycle::tests::preflight_refusal_never_reports_a_handoff
desktop::recycle::tests::only_a_missing_original_confirms_the_shell_result
desktop::recycle::tests::reviewed_file_is_pinned_until_final_check_and_late_companions_block_release
jobs::recycle::tests::only_a_confirmed_receiver_changes_the_original_status
jobs::recycle::tests::partial_or_inconsistent_evidence_cannot_reach_the_receiver
jobs::tests::recycle_checks_real_archive_header_instead_of_extension
jobs::tests::recycle_requires_complete_extraction_and_non_skip_policy
nested::recycle_tests::open_editor_blocks_parent_and_workspace_but_not_similarly_named_files
nested::recycle_tests::registration_is_excluded_while_receiver_is_active
```

只有句柄和文件身份测试使用临时普通 ZIP。它核对持有句柄时写入被拒、同名同内容换包导致旧版本失效、迟到的普通分卷同伴阻止提交。其余测试使用内存结果和替代接收器，覆盖成功、取消、失败与混合回执。这里的验证不涉及真实删除。

### 私有桌面实窗

- 2026-12-29 16:08 UTC，Windows x64，144 DPI，显示模式 160 Hz。窗口与配置按场景隔离，分别在独立 Win32 桌面和 Job 中运行。使用包含私有 OLE 测试代码的 GPUI 调试构建，EXE SHA-256 为 `ca55c1db24de472ad1397106a863ea77a34048a42623cb7c8ae2b07f216a69f8`，不作发布构建或性能证据。
- `evidence/desktop/recycle-1518-01/workbench.json` SHA-256 为 `be4e85fd06f4bf9d1773cbbab99bd1a2f188ff913f8dd9c7adb5dbce0033242e`。三个场景均通过，三个进程正常退出，无遗留子进程。逐项核对了检查点、12 张截图摘要和源 ZIP 的文件标识、修改时间、字节及最近记录，未产生解压输出。

| 场景 | 检查结果 |
| --- | --- |
| `manual` | 菜单进入确认框。完整路径与影响说明可见，Esc 后文件列表恢复。再次确认被隔离策略拒绝，原标签仍可用。 |
| `automatic` | 选中一项后触发整包回收命令，范围仍是整包。关掉回收后主按钮恢复“解压”，重新开启后普通和深度文案分别明确回收。收起完成选项后可撤销已勾选的回收。整包请求被隔离策略拒绝。单项与跳过策略均在提交前收到范围限制提示。 |
| `inner` | 普通 ZIP 中打开另一份普通 ZIP。内层菜单仍有“保存到外层”和“解压到…”，不出现手动和自动回收入口。 |

视觉复核 `manual/01-review.png` 中完整原包路径分行显示，影响说明与按钮无重叠。`automatic/01b-deep-compact.png` 实际客户区为 1125 × 735 物理像素，固定按钮和取消操作相距 15 像素，勾选项滚出视区时“深度解压并回收原包”仍完整可见。没有检验其他 DPI 或真实读屏设备。

### 资格检查、续接和键盘确认

- `25aa585` 和 `173d4e4` 在表单与工作线程共用回收格式和分卷名称判断。表单不等待后台编辑登记锁，登记表正忙时给出重试提示。内层标签、编辑工作副本仍在使用时指出具体处理方式。提交前重新核对，最终放行仍由工作线程执行。
- `850343d` 在续接时把仍待授权的跳过选项写成“跳过并保留原包”。切到跳过立即清除并隐藏回收选择。切回停止或自动改名不会恢复勾选，过期点击不能绕过限制。初次解压仍保留明确的回收意图，范围或策略冲突时禁止提交并提示原因。
- `evidence/desktop/logs/e06-final-01-1518.log` 中上列 10 项和 `desktop::recycle::tests::the_sheet_and_worker_share_format_and_split_name_rules` 共 11 项通过。另有 `e06-resume-02-1518.log` 中两项纯内存表单测试通过，覆盖初次解压的危险按钮、续接策略变化、过期勾选与重新授权。它们没有创建回收任务。
- 16:52 UTC，新建 x64 Debug 副本 SHA-256 为 `56c8469f4dedce22c40d4c4fe92e55d1766c56752582e932734e027fb2b02501`，144 DPI、显示模式 160 Hz。回执 `evidence/desktop/recycle-1518-02/workbench.json` SHA-256 为 `e8e2953d3ba426f84170511fb288fa78905ecf9f6038f4d63bc3b797a84934ac`。5 个独立进程均正常退出，17 张截图摘要通过，所有样本的字节、标识、修改时间、最近记录均保留，无解压产物。
- 本轮增加三个核对点。内层标签打开时返回外层，提交前已有占用提示。以普通 ZIP 结构创建的本地 `.cbz` 在普通解压中拒绝回收，撤销后警示消失，切到深度解压不再复用普通格式限制。本测试没有执行深度回收。手动回收确认框和自动回收目标字段收到 Enter 均未提交，字段保留焦点，状态提示能被 UI Automation 读取。显式点击仍能到达隔离拒绝。

### 紧凑窗口的确认提示

16:57 UTC 分别新建两个双文件 ZIP，文件名和内容一致，两次归档摘要不同。Windows x64 独立 Debug 构建使用经过散列校验的 GPUI D3D、Drop 补丁和相同的两份引擎，没有私有 OLE 挂钩。窗口客户区 720 × 490 逻辑像素，144 DPI 下为 1080 × 735 物理像素。通过界面元素边界和实际截图双重判断，不把此轮用作性能数据。

- 修复前的 `9f0d5258820590e6bf7e5233a065205af3328ebd9d4fbca8f1d5f3460c4c63f9` 中，`recycle-keyboard-before-1518/keyboard/02b-field-compact.png` 的状态提示遮住了取消按钮的一部分，两者相交 57 × 28 物理像素。新增的矩形断言按预期失败，进程已正常退出，原包完整。
- 危险对话框的表单提示改为使用页脚左侧空白。无法并排时将提示移到按钮上方。提示“请核对操作，再选择确认按钮。”不假定按钮的相对方向。
- 修复后 `27f18d9bd3a13586e7c77b787dad11cbe9f228f641a611df9fc1521dcef6e1ef` 的 `recycle-1518-03/keyboard/02b-field-compact.png` 中，提示右边界为 492，取消按钮左边界仍为 660，实际间距 168 物理像素。取消与解压按钮边界均未改变，显式提交被隔离策略拒绝。
- `evidence/desktop/recycle-1518-03/workbench.json` SHA-256 为 `0b784e51c864e295ab04686e4a6db587afaea8bb869f4f9b7812b9373d5595bb`。复核同一组 5 个场景、18 张截图、5 个正常退出的进程及原包状态。没有遗留子进程。另有 `evidence/desktop/logs/e06-resume-03-1518.log` 中两项续接表单测试和一项消息作用域测试通过。

复跑使用工作区内专用新建测试构建和全新证据目录。参见[私有桌面与构建约束](desktop-integration.md)。将三个 TEMP 系列变量指向本次工作区内的隔离目录，`$Candidate` 指向已核实的测试 EXE，`$Output` 指向尚不存在的回执目录。

```powershell
python -B -X utf8 scripts/native-bench/workbench_recycle.py --exe $Candidate --out $Output
```

仍未实测正式构建接入系统回收站、回收后从系统还原及逐字节复核、成功后的标签和最近记录清除、真实并发编辑期间完成移交或 Ctrl+Delete 的物理按键。回收后的清理和还原验证仅可在获准的可丢弃系统中进行。深度续接按钮和批量结果分组已接入状态，尚需实窗回归。

## 自动回收与第二次确认

2026-12-29 UTC，10c84fc。用户选择整包解压后回收原件，如果已有同名项，需要在下一层继续显示来源完整路径、回收条件和最终按钮的回收动作。旧的改名分支还允许隐式 Enter 提交。修正后即使上次核对的冲突已经消失，只要本次还包含回收，确认页就继续使用明确的回收动作和危险操作键盘规则。显式选择范围、禁止跳过、格式限制、原包版本和完整性条件仍由现有校验控制。

隔离模式允许只读核对冲突。提交入口、两种任务派发入口均检查隔离标记，禁止带回收的请求进入工作线程。系统回收服务另有最后一层检查。下述测试没有点击最终回收确认。

- Windows 11 x64 本机，144 DPI，测试配置和 ZIP 完全独立。使用 `workbench_recycle_review.py` 验证替换、改名、改换目标后无冲突三种情况。先手动看同名列表，退回，在提交后再次核对。窗口缩至 720 × 492 逻辑像素，检查取消与最终按钮的边界、默认焦点、Enter 不提交、Esc 返回草稿。关闭后检查原包及旧目标内容、文件身份与修改时间、临时目录中未生成额外文件、最近记录仍在。
- `rc-test-01` 的实窗使用 Debug `df53205d3d1a4c0a8a71eb1ba40ce41f228498f826b753e5e333bae9dacdb7b0`。上述 3 项和既有 5 项隔离验证共 8/8，8 次启动、27 张截图，见 `evidence/rc-test-01-aud.log`。首次单元编译错误来自 GPUI 通配符导入与 Rust 测试属性同名。改成显式导入后 `recycle-confirm-02` 的 119 + 104 项通过，定向 Clippy 通过。新版面板的位置复测再跑以上 3 项，回执见[解压位置](extraction-location.md)。
- 未动用系统回收站，未执行真实替换或回收。最终 Windows 行为、系统恢复和回收后的状态清理仍待获准隔离环境检查。

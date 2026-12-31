# 原生批量解压与恢复

基线为 `e3aa609c779e430669dd184e6134704f172bc8ba`，范围涵盖 `frontend/deep-extract.js`、`app.js` 第 839 至 1301 行、`archive-recovery.js`、批次续跑日志、深度解压引擎及恢复目录索引。逐项结论见下表。证据目录是 `evidence/browser-model/`，本地日志、回执和截图与源码分开保管。

| 范围 | 实现与验收要点 |
| --- | --- |
| D02 限制 | `batch/window/advanced.rs` 使用十进制 GiB 读写，保留字节精度。引擎默认 8 层、256 个包、10 万文件、20 GiB 解码及 1 GiB 剩余空间。根包计第一层，节点数按不同节点计算，文件与解码量累计重试。会话开始前可选恢复目录，开始后继续使用已登记位置。 |
| D03 暂停与结束 | `batch/deep.rs` 和 `window/receipt.rs` 按会话和成员编号绑定继续或跳过。回执分开呈现待处理项、输出目录、保留的成员、保持完整的容器和原包。更换待处理项需重新输入密码，结束会话保留原包及恢复目录。 |
| D04 普通批次 | `plan.rs`、`run.rs`、`report.rs` 保留原行号、冲突与目标修订。普通解压按序号独立输出，智能解压由引擎决定输出位置。只重试失败包和只重试跳过成员分别验证，按成员重试不会在重启后退化为整包。 |
| D05 中断与续跑 | `batch/recovery.rs` 通过 `batch_resume/journal.rs` 在每项派发前登记。下一项确认上一项完成，异常退出时最后一次登记为曾中断，只有未开始项可显式继续。整个深度组一次登记，不能在中途误认同组分卷尚未开始。记录不保存密码、替换或回收授权。损坏记录允许另存备份，未知版本保持原样。 |
| D06 目录 | `85eb7f8`、`7e38074` 加入按行勾选、汇总数量与容量、最后修改时间、刷新和活动窗口跳转。高亮行用于查看，回收只对单独勾选并二次确认的目录生效。返回后重新检查，只有相同 ID、版本且仍符合回收条件的目录会保留勾选。单次上限沿用引擎的 32 个。忙碌、活动会话、内容已变化、旧版或无法完整核对的目录不能直接回收。 |

## 已运行的定向测试

2026-12-29 x64 Debug，`batch-tests1.log` 的 SHA-256 为 `2aa816b4606ddf6524e35067b01f3869fd8086a8bac3b0ff659731e3636ce64e`。24/24 项通过。使用 `native/src/batch/verify.ps1` 逐项核对精确名称，创建一次性配置，涉及写入的测试再按场景启动独立进程。普通临时文件覆盖确认替换、迟到冲突、选择性重试、停止与取消、异常退出、续跑、累计限制、分卷合并、结束保留、重复 ID 和刷新后撤销失效勾选。预置回收请求在未授权阶段即被拒绝。没有进行真实回收、注册、用户配置、事务、数据流写入、特殊文件系统、真实磁盘耗尽或权限变更测试。

```powershell
. .\scripts\native-env.ps1
cargo test -j 4 --manifest-path native/Cargo.toml --offline --locked --lib --no-run
.\native\src\batch\verify.ps1 -Runner <上一步输出的库测试程序> -WorkerDirectory <同源码的两个辅助程序所在目录>
```

`verify.ps1` 复制辅助程序及来源清单匹配的运行库到独立临时目录，核对每个预期测试名。正式版辅助程序在自己的目录中查找编解码器。

## 完整窗口回归

测试工具在 Win32 私有桌面创建独立进程组和一次性用户配置。场景分别核对普通文件内容、原包字节、UI Automation 控件、进程退出和每张截图。2026-12-29 实机报告 DPI 144、刷新率 160 Hz。这里没有测帧率。

```powershell
$exe = '<解包目录>\qing-zip.exe'
python -B -X utf8 scripts/native-bench/workbench_batch.py --exe $exe --out evidence/browser-model/batch-repeat
python -B -X utf8 scripts/native-bench/workbench_batch_deep.py --exe $exe --out evidence/browser-model/batch-repeat-deep
python -B -X utf8 scripts/native-bench/workbench_batch_resume.py --exe $exe --out evidence/browser-model/batch-repeat-resume
python -B -X utf8 scripts/native-bench/audit_workbench.py --pixels browser-model/batch-repeat browser-model/batch-repeat-deep browser-model/batch-repeat-resume
```

第三个场景文件中的 `interrupted` 会故意结束它自己临时创建的进程组。依次检查临时根、独立配置、启动文件、进程句柄、PID、Job 成员身份及首个登记项，才提交非零退出码 79。该段单独记录为 `interrupted_run`，验证退出原因、进程组清空和日志重放。常规退出审计只统计其后成功重启的进程。无需模拟中断时可仅运行 `--cases stopped damaged`。

| 证据目录 | 通过 | 正常启动 | 截图 | workbench.json 的 SHA-256 |
| --- | --- | --- | --- | --- |
| batch-debug2 | 3/3 | 3 | 12 | `39dc5a7fd57d3a2dbad212db65a3d0ad88e9acdb51bc57b242f22b584584ba8f` |
| batch-debug2-deep | 3/3 | 5 | 25 | `742a95f65a19e22ff625b36f552e223071e94c80f80d8cd2333c2e3a00d0affb` |
| batch-debug2-resume | 3/3 | 5 | 13 | `515cda2d3080a0111987398f35f4f902f9597904dc6b954a0e247a9dfe0adee9` |
| batch-debug3-resume | 3/3 | 5 | 13 | `3b7d3979cb124f01e9f06b49ebbc520f3882f65c6c95e8ba8903021486094a3d` |

前 3 组使用 Debug x64 `d6cbbc5a8c7d42c83991603e066310b96e5a57ccecc79275dd93ca3962da07b4`。最后一组使用包含 `6c025b0` 的 Debug x64 `e577ae1a475fa311c302a27810445bef458b948fe1865468aefe3fb5f8267f7a`。两版辅助程序一致。实测结果如下。

- D02 和 D03 共用普通 ZIP。设置累计文件数为 1、选择临时恢复目录后，两包暂停，检查第一包的已校验字节，先只继续第二个待处理项，再处理第一个。另一组生成两份同密码内包，确认切换节点会清空输入，明确填入已知密码后只展开一个，跳过另一个仍保留原始内包字节。
- D04 验证去重、移除、失败后只重试一包、取消确认无写入、迟到的同名文件要求重新核对，以及智能解压只重试跳过成员。
- D05 `81975d9` 在进入任务页后异步读取持久批次。切换页面或收到新结果时旧请求失效。首包 600 个文件后停止，关闭应用再启动，只继续后两包。另一组在首包登记后模拟中断，确认“任务 → 主页 → 任务”仍能找到中断记录。重启后加入的普通文件没有被覆盖。恢复成功后旧入口消失。新截图 `batch-debug3-resume/interrupted/03-recovered.png` 同时显示中断提示和待核对目录。损坏记录可逐字节备份，未知版本保留。首轮测试曾由隔离工具拒绝未经初始化的临时配置，改为先调用原有 `environment` 再写入合成记录。
- D06 活动目录无回收按钮，从工具箱返回原处理窗口。结束两次会话后多选、进入确认、返回并保留勾选。给其中一个目录加入普通临时文件，刷新与重启均确认它已不可回收。重启不复用旧选区或会话。截图初审发现两个长目录开头难以区分，`6c025b0` 增加了目录编号前缀。真实回收及活动桌面的前台切换尚未验证。

以上是阶段性 Debug 证据。Release 复测、真实低磁盘与授权受限的隔离测试仍单独记录。

## ab6 同版 Release 回归

2026-12-29，x64 便携包 `bd54fa56`，主程序 SHA-256 `610668e4c7ea4a47c8047c7d0a404359dc5e155d5aa2703c023bdf8d54e3568b`。沿用上面的私有桌面和原包逐字节核验。常规退出审计覆盖 17 次启动，另有 1 次自有进程组的受控中断。

| evidence/browser-model 下的目录 | 通过 | 正常启动 | 截图 | workbench.json 的 SHA-256 |
| --- | --- | --- | --- | --- |
| batch-ab6 | 3/3 | 3 | 12 | `159e45adc7da87e45735444f6409a805f830f3131db88decaa2eec1bd8144dbb` |
| batch-ab6-deep | 6/6 | 8 | 32 | `eb1f927f8a4703c910cbc1e359f64e7968fc87d43e4a0a7b19ba23daaef2794d` |
| batch-ab6-resume | 4/4 | 6 | 16 | `9f4bd88b2c78554670b7fcc4b5289dcfc5d2d959f41a4557f39ed22bf2e857d2` |

除 Debug 上的场景，新增下列检查。

- `containers` 在内包中放入 Office、APK、JAR、EPUB 的目录标记，全都使用 ZIP 后缀。四份容器保持原字节，旁边的普通 ZIP 正常解开。只验证标记判定，没有运行文档或应用程序。
- `reserve` 将剩余空间设为 999999 GiB，核对提示和未发布的输出，再改回 1 GiB，原会话可继续。没有填满磁盘。
- `republish` 让生成的常规文件占住目标目录，确认已校验数据仍在恢复目录。移开该文件后重试，核对目标内容、原包和占位文件均正确。截图 `batch-ab6-deep/republish/02-not-published.png` 同时暴露出文案错误，实际写入零文件却提示“部分结果已保存”，首轮功能通过不代表提示准确。
- `cancelled` 首项登记后取消，后两项均未启动。进入放弃确认后返回，队列字节不变。再次确认后只移除队列，原件和已有输出保持不变。

## 深度解压保存失败回执复测

2026-12-29，`2dd97ed` 修正了上轮已保存数为零时的提示。x64 Debug 主程序 SHA-256 `5e0b5a838880fa258074ef47c00d584c8b2aca3d6e113002611f9cd1af789116`。私有桌面、G 盘独立临时配置，样本均为自建 ZIP 和普通文件。

复跑 `workbench_batch_deep.py --cases republish partial_publish`，指定同一解包目录的 `--exe` 与独立 `--out`。本轮 `evidence/browser-model/resume1-workbench_batch_deep` 两例通过，`audit_workbench.py --pixels` 核对 2 次启动和 6 张截图。`workbench.json` 的 SHA-256 为 `3faa7d066aeedd9dc06e98a6a96841e0e7643278669eea53ff0dece8d369c440`。

- `republish/02-not-published.png` 显示已保存 0 个文件，唯一结果为“等待保存”，可进入恢复目录，无“查看输出”。核对已解码的 30 字节暂存文件及真实恢复目录。移开占位普通文件后执行“重新保存”，仅输出正确的 `alpha/alpha.txt`。
- `partial_publish/02-one-saved.png` 首个文件落盘后用数量上限暂停，临时移开首批输出目录，用普通文件占住原位置并恢复任务。第二项保存失败时显示已保存 1 个文件、先前登记的输出路径及恢复目录。还原首批目录并点击“重新保存”，最终只包含首项 30 字节与第二项 31 字节，内容均正确。
- 两例分别核对占位文件和源包未受损。保存失败没有误入成员密码或普通继续流程。本轮未单击资源管理器入口，未验证已被外部移动的首批目录能否通过历史路径打开。物理磁盘耗尽、权限变化、特殊文件系统和 Release 复测仍未覆盖。

## 深度限制和会话回执

2026-12-29，`6a12108` 让主窗口与批量窗口复用十进制 GiB 编辑逻辑。现有解码和预留空间字节数不再通过整数 MiB 往返。继续任务沿用已有恢复目录，界面不再提供无效的目录修改框。

`2ca8e83` 将待处理节点、解压限制、冲突策略和完成选项绑定到当前会话。继续请求被拒绝时可返回仍有效的待处理会话，不能从旧任务通用重放。取消结果若带有新会话状态，也会替代旧回执。只有实际发布的目录可作为查看输出的依据。任务完成后收到迟到的取消消息，已结束的会话不会继续阻塞后续队列。

`c85daa9` 对来源状态未能确认的情形单列“结果未确认”，既不报已回收，也不报已保留。没有在工作主机触发真实回收。

`evidence/browser-model/resume5-limits.log` 记录 2 项内存测试，核对非整 MiB 的数值往返和未确认的来源状态。`resume5-deep-final.log` 记录深度会话及队列 17 项定向测试通过。`resume5-clippy.log` 为对应原生目标检查结果，依赖 qzip-rs 仍有未使用代码警告，proc-macro-error2 有未来兼容提示。本节只记录逻辑层的核对。

### 快捷解压中的三层续接实窗

2026-12-29，x64 Debug 主程序 SHA-256 `56c8469f4dedce22c40d4c4fe92e55d1766c56752582e932734e027fb2b02501`，G 盘独立临时配置、私有桌面、144 DPI、957 × 771 客户区。复跑 `scripts/native-bench/workbench_deep_session.py --exe <主程序> --out <新回执目录>`。唯一用例通过，`audit_workbench.py --pixels` 复核 1 次启动、5 张截图。`evidence/browser-model/resume7-workbench_deep_session/workbench.json` 的 SHA-256 为 `72c05e07c2ff71dcef9f73c736302a59cea12477d68d35d39ffb12f684e7d98b`。

自建三层 ZIP，设置深度 1、解码量 1,114,111 字节、预留量 1 GiB 加 17 字节及同名自动改名。第一次不修改限制直接继续，被拒绝后返回原会话。只调整深度为 2、再调为 3，最终解码总量 1,095,076 字节，大于整数 1 MiB。界面保留同名策略，运行中未出现恢复目录编辑框。发布目录仅有 `final.txt`，逐字节相符，原 ZIP 的文件标识、修改时间与内容未变。未经验证的项目包括预留量临界磁盘行为、异常中断及真实回收。

### D02 与 D03 的续接回归

2026-12-29 在 G 盘临时普通文件、私有桌面、隔离配置中复跑 `workbench_deep_session.py --cases limits`。两轮 x64 Debug 均实际经过深度 1、2、3 的续接，均在限制未调整而操作被拒后找回有效会话。两次均保留 1,114,111 字节解码上限，实际解码 1,095,076 字节，检查源包的字节、文件 ID 与修改时间。两个最终文件的 SHA-256 均为 `8419370552edd6eb24752d298cbc98718fed00619b8e592ca4b062b511aec55d`。

| 证据目录，位于 `evidence/browser-model` | 主程序 SHA-256 前八位 | 通过 | 截图 | workbench.json 的 SHA-256 |
| --- | --- | --- | --- | --- |
| resume9-workbench_deep_session | `fd75795b` | 1/1 | 5 | `d65af0240c8e9f8767dceb732d80c188ced94efa05a8be809bd51053febbbf88` |
| resume11-workbench_deep_session | `e68fe012` | 1/1 | 5 | `c33341a60ff6214ef246554d9ecfc27ad7030d4a7c11a6c633f9473f114274f0` |

完整程序哈希见[浏览与焦点复测](browser.md#键盘与虚拟列表回归)。对应两份审计日志均通过像素与退出状态核验。D03 的零项及部分发布后重新保存见本页前述独立用例，使用另一版 Debug 程序。当前两轮仅覆盖限制拒绝和续接路径，未模拟磁盘耗尽、权限变化、意外断电或真实回收。

### 批量与双栏的 UIA 字段和提示

2026-12-29，Windows x64 Debug，隔离配置和私有桌面。复跑命令为 `python -B -X utf8 scripts/native-bench/workbench_protected_fields.py --exe <主程序> --out <新回执目录>`。主程序 SHA-256 为 `08f6a5322509dadeffe51b1215dd0de18655a0abfac5f9d74404d70061ad01af`。`24db011` 的三例均通过，`evidence/browser-model/resume16-audit.log` 核对 3 次启动、5 张截图和退出状态，`resume16-workbench_protected_fields/workbench.json` 的 SHA-256 为 `0e95bcc209b22d31601977fdefd82372ae40da2617d2ef5f08e135d0c553232c`。

- 单项处理、深度解压原包、双栏压缩包的三个空白密码框在 UIA 中均为 `IsPassword=true`。批量输入路径、保存位置、双栏文件名编码页均为 `false`。脚本只请求控件的公开名称、类型、进程、保护标志和播报级别，未请求输入值，未输入或提交密码。
- 批量标题包含 0 项和 1 项两种计数。提交空路径后的提示为 `LiveSetting=Polite`。打开临时配置内刻意截断的批次记录后，备份提示为 `Assertive`。关闭窗口后，受控归档、文件清单和损坏记录的字节未变。
- 这组验证覆盖 UIA 属性。没有启动批次、备份或回收，也未测读屏器的实际播报顺序、替换确认及运行中进度变化。

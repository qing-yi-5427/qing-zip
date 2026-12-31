# 原生压缩选项与预设回归

2026-12-29，Windows x64、144 DPI、160 Hz 显示模式。原生程序和 Job 子进程运行在非活动私有桌面，按场景建立临时普通文件与独立配置。只操作本程序窗口。`--compress-files` 和 `--compress-folder` 模拟资源管理器提交到进程的参数，未注册或调用真实资源管理器扩展。这里只验证功能，不计时。

## 第六轮 x64 便携版

Release ab6 在同一份便携包一轮完成 19/19 个场景，含 25 次程序启动、60 张原始截图。构建起止提交均为 `bd54fa56a61f157d09814f3eaac936e631f0ad46`，工作树干净，未复用旧二进制。`dist/ab-workbench-6/build.json` 的 SHA-256 为 `1f8762cde87b33fe51102cc218b1f4d21e7bb0cdeb95224ee6f9302109d4026c`。

- 在直接启动的 `shell_times` 中，进程退出后保留五项时间设置，重开回读与工作台相同。输出修改时间与来源一致，源文件访问及修改时间未变。
- 在 `shell_preset` 中，首次程序退出后读到一条预设。重启后取回、应用、写成 Copy 并独立解出原始字节，删除后确认预设清空。检查过预设不含测试密码或来源路径。
- 其余 17 项也在同轮回归，三卷尺寸、解码流摘要和下列 11 组算法均吻合。两条旧失败已在此轮通过，保留早期记录以供追查。重启后只读复算了本轮回执摘要、进程退出状态、全部图片摘要及非空像素。

## 第五轮与调试版对照

Release ab5 来自 `9a8b026`，`dist/ab-workbench-5/build.json` 的 SHA-256 为 `e8057b6ba16a21e0bd37ce2d44f758c8a6e27cd7ce4fef8d2893faef809da22d`。这批 19 个不同场景中，17 个通过，两个从右键直接进入的保存场景失败。后两项在修复后的 Debug 单独回归。两版结果不能合并称为一个发行候选全部通过。

| 版本 | qing-zip.exe SHA-256 |
| --- | --- |
| ab6 | 610668e4c7ea4a47c8047c7d0a404359dc5e155d5aa2703c023bdf8d54e3568b |
| ab5 | fd744b367525b0fc57ddae66d48894d9e5b18459522c0957ace54808f73c4f36 |
| Debug 532db1d | 7e555723032a9b8c0de14f84666741aa3c5201442987953f22fc08645b9bef40 |

下表只收录完整成功的回执。每次启动均正常退出，退出宽限期后 Job 无残留。Debug 版使用独立副本、相应 Debug 辅助程序和 ab5 运行时。该目录下 `inputs.json` 的 SHA-256 为 `320c8db78a0ffd8eb7c3f2e1bd51b63dee219ef295770b3dcfa08f246eaf6d77`。

| evidence 下的目录 | 版本 | 场景 | 原生启动 | PNG | workbench.json SHA-256 |
| --- | --- | ---: | ---: | ---: | --- |
| workbench/options-ab6 | ab6 | 19 | 25 | 60 | edd5fb99e33a00a9c8098196be389c87e568b824b4988d2267ea3314038384bd |
| workbench/options-03 | ab5 | 13 | 16 | 34 | e588b58608c59a76ee2772cc5b712eca748b2af293672fc9d0e44f55627a20c3 |
| workbench/options-04 | ab5 | 4 | 4 | 14 | 9e8ee2f4f5c5f6176785f7ff86a30c9b46a67c38c8feb70dd76c5562968593ca |
| workbench/options-debug-02 | Debug 532db1d | 2 | 5 | 12 | 69f5dd35d2ded2424377e3300b950f5dd7ee311061ae627d8c553c87c43a661b |

## 已核实行为与限制

- **C04 方法和级别**。`menus` 读取全部 20 个格式名称，核对 ZIP、7Z、ZIPX、SFX 的方法清单、仅存储和级别 0 双向联动、恢复普通级别及 TAR 不适用项隐藏。Brotli、LZ4、LZ5、Lizard、LZH 的级别菜单分别为 0/1/5/9/11、1/5/9/12、1/5/9/15、10/19/29/49、0/5。
- **C04 实际输出**。以同一份 205,920 字节的 `记录.txt` 创建 11 个包。ZIP 的 Deflate、Deflate64、ZSTD、Store、BZip2、LZMA、PPMd 分别读到方法号 8、9、93、0、12、14、98。ZIPX 的 Store、XZ 为 0、95。7Z 为 Copy 和 LZMA2:18。逐一比较解码结果、原件和已知输入，核对读取前后包摘要。Python `zipfile` 直接解码 Store、Deflate、BZip2、LZMA，ZSTD 用包内 NanaZip，其余用包内 7-Zip。这里的引擎命令独立于界面结果，部分算法与创建端共用同一上游实现。此套件只覆盖上述 11 个实际输出。其余 7Z 和 SFX 方法另由 `workbench_formats.py` 检查。
- **C05 分卷和范围**。`invalid` 在提交前拒绝 8589934592 MiB、0 或 257 个线程、Deflate64 字长 258，核对逐项提示和无产出。`volumes` 选择 LZMA2、2 线程、字长 32、1 MiB 字典、16 MiB 固实上限和 1 MiB 分卷。确认计划前无文件，确认后 3 卷分别为 1,048,576、1,048,576、163,185 字节。从首卷读取固实标记和 LZMA2:20，按成员顺序解出两个各 1,130,000 字节的输入，逐字节相等，解码流 SHA-256 为 `b5c38128c6607dc0a93f885a29e0e275f54dcc5752753901754857f9bbfe86d2`。未独立测量实际并发线程数、字长与块上限，未覆盖缺卷和所有非法组合。
- **C07 时间**。普通工作台 `timestamps` 和直达 `shell_times` 采用固定源文件访问与修改时间，选择写入创建时间和访问时间、略去成员修改时间、归档取最新来源时间、保护来源访问时间。核对 7-Zip 读取的成员时间到秒，原件的访问和修改时间及输出时间用纳秒字段比较。检查配置并重开窗口回读下拉项。确认了普通文件访问时间未变化，未触发恢复失败，不能推断所有卷和策略下均能还原。
- **C08 预设**。`preset` 与 `shell_preset` 从保存和取消同名替换开始，之后确认替换，重启切换 ZIP 到 7Z，分别取消和确认，创建 Copy 输出并逐字节回读。在设置页删除，复核空态与配置落盘。只对本轮合成输入检查预设字段白名单、无来源路径、无测试密码。`old_levels` 以合成旧偏好检查 Brotli 旧版 9 映射为最高 11，`levelVersion=2` 的 9 原值保持。未穷举所有旧格式及并发编辑。

## 失败和重试证据

- ab5 的 `evidence/workbench/options-01/workbench.json`（`7f055e5d29e9610fee5f6fdbf5ee419d7e8da11dc581f6b6070b92c4b15cf06f`）中，`shell_times` 的内容和时间正确，进程正常退出后找不到所选时间偏好。
- ab5 的 `evidence/workbench/options-02/workbench.json`（`f9a489db09a55aef0b7e0f95006bb2f45a388690536cf7772e19a5c24029e0b3`）中，`shell_preset` 窗口显示保存，首次进程正常退出后无设置文件、预设数为零。重开窗口看不到预设，见 `shell_preset/04-restart.png`。此时断言终止第二个私有 Job，未计入正常退出数。
- 上述两份回执还含脚本误认首页控件、完成状态或取消操作等早期失败。另有 `options-debug-01` 在设置链接下滚前结束，完整用例以 `options-debug-02` 为准。保留原文件，不把脚本校准误报成产品缺陷。
- `532db1d` 的 Debug 复测两项通过，之后使用 ab6 重新完成整套回归。回执生成后又增加完整运行时清单、格式顺序、额外空成员和所有流字典检查。已用原回执复核格式顺序，并以独立创建的普通 7-Zip 三卷样本检查读取器。本页 ab6 回执已包括这些断言。

## 复跑

在已审核的完整 x64 便携目录运行，替换以下路径。回执目录必须是新目录。脚本默认运行 19 项，支持 `--cases shell_times shell_preset` 等子集。不要指向用户安装目录或真实配置。

```powershell
python -B -X utf8 scripts/native-bench/test_creation.py
python -B -X utf8 scripts/native-bench/workbench_options.py --exe 'dist/<候选>/<便携目录>/qing-zip.exe' --out evidence/workbench/options-next
python -B -X utf8 scripts/native-bench/audit_workbench.py --pixels workbench/options-next
python -B -X utf8 scripts/native-bench/audit_workbench.py --pixels --index docs/native/creation-options.md
```

最后一条命令只读复核本页成功回执的程序与 JSON 摘要、进程状态、截图全集、PNG 摘要和非空像素。它不会重建已清理的临时归档，也不能代替检查界面与文件语义。

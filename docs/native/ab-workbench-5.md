# 第五轮桌面回归和独立修复核验

2026-12-29 UTC，Windows 11 26300 x64、Ryzen 7 9800X3D、RTX 5090 D、144 DPI、系统枚举刷新率 160 Hz。每个程序在独立 Windows 桌面中由 Job 管理，使用新建临时配置和普通文件，通过可访问控件定位及向对应窗口发送操作。结束后检查退出码、子进程、相关原包和输出。没有修改安装、系统关联或用户文件。此页只汇总功能和界面检查，启动数据见[设备初始化测量](device-startup.md)。

## 构建身份

| 别名 | qing-zip.exe SHA-256 |
| --- | --- |
| ab5 | fd744b367525b0fc57ddae66d48894d9e5b18459522c0957ace54808f73c4f36 |
| 并行调试版 | 207d986d5315cd36558156e32c013c4a76e86aac851f2ec2bcf1dc1af0462fe0 |
| 构建验证版 | 8b883e4f5778c8514b2c9a03a079562406293ee1d559be5a1a4788254de19af2 |

- ab5 来自干净提交 9a8b026，完整重建。dist/ab-workbench-5/build.json 的 SHA-256 为 e8057b6ba16a21e0bd37ce2d44f758c8a6e27cd7ce4fef8d2893faef809da22d。
- 并行调试版用于开发过程中检查任务调度和退出。与 Release 结果分开。
- 构建验证版来自 HEAD 4870403，dirty=true。通过双阶段构建复用验证，含 Direct3D 单次创建、压缩范围修正、预设持久化、焦点边框和并发受理。dist/checked-gpui-d3d/build.json 的 SHA-256 为 04559e4b1089bf465107294bb25498403893fc0a1e6e2daece3387e938f1ccb7。只作功能核验，不能作为对外发行物。

## 真实窗口与文件

ab5 参加下面前 12 组的 49 项检查，启动 55 次、另外投递 3 次、162 张截图。涵盖工作台和工具窗口生命周期、列表及预览、压缩、添加与同名复核、升级配置、任务重试、编辑会话、嵌套写回、菜单、ZIP 与 RAR 恢复、校验和分割合并等。另见[预览专项](preview.md)、[密码本](passwords.md)、[文件投递](desktop-integration.md)和[压缩选项](creation-options.md)，各报告的案例有重合，不将它们相加充当覆盖率。原始 ab5 存在独立压缩窗口时间及预设不落盘的问题。解压菜单三次重放出现约一个像素偏移，保留失败回执，不将该组作为成功延迟测量。

构建验证版的 7 组 33 项、41 次启动和 3 次另行投递均通过，103 张截图。包含所有 19 项压缩选项检查，原先从资源管理器命令行直接进入的两个问题已在这版以重启和实际输出检查通过。单文件与分别压缩恢复保留完整原始文件名，单独输入日程.txt 的预期输出为日程.txt.zip。旧版候选的脚本预期请从相应提交读取。

### J03 / J04

| 场景 | 构建验证版结果 |
| --- | --- |
| 两个解压加一个列表 | 8,700 和 7,200 个小文件同时解压。独立进程转交第三个 ZIP，确认新标签内特有的文件名。受理两个任务时发出第三次解压，原表单提示任务已满。返回后核实两项同时运行，再逐个比对 15,900 个文件内容。第三包未创建输出。 |
| 单独取消 | 8,100 项先启动，4,700 项后启动。按含完整任务名的 UIA 控件取消第一项。历史记录分别为已取消、已完成，取消组没有目标目录，另一组逐个比对正常。 |
| 目标重叠 | 8,400 项解压至 busy。第二包输入 busy 作为父目录，调度器拒绝并保留表单。删掉冲突的后缀后提交，两个任务共 8,402 个文件逐一验证通过，历史没有多余的失败任务。 |
| 关闭与返回 | 8,300 项任务运行时关闭窗口，先选继续运行，再次关闭并选择取消任务退出。正常退出，当前样本没有输出目录，也没有剩余进程。不能将本次早期取消的现象推及已提交部分文件的情况。 |

并行调试版较早的 overlap 只检查 7,100 加 6,300 项及第三个列表，后续构建验证版加入了第三次解压被拒绝的严格检查。所有场景复核原件摘要。仍需在后续构建补齐同源、输入输出交叉、带编号的深度解压目录及多窗口占用的完整实窗验证。

## 命令行回归

ab5 的 obz.exe 通过 28 个 RAR 场景、71 个 ZIP 互操作与恢复检查。未标编码文件名中自动判定 206 项，计入显式纠正后解出 208 项。evidence/ab5-rar-recovery.json 摘要为 b49feb9a05078c0b38367b6a7f6b75743becf35d9568e7ca1b7e10dcfdbceb1b，evidence/ab5-zip-recovery.json 摘要为 ce994f0da0e61d2326aa3c57fbe6f604b679af968166245345995945cf7036fd。

## 本地回执索引

| evidence 相对目录 | 构建 | 场景 | 启动 | PNG | workbench.json SHA-256 |
| --- | --- | ---: | ---: | ---: | --- |
| workbench/ab5-workbench_windows | ab5 | 4 | 5 | 11 | 68ff7aee4bc6931930c7121523a4919beadfa5baa3a6198bb919930d3b6f251f |
| workbench/ab5-workbench_create | ab5 | 1 | 1 | 6 | 7ea961bf439faedb59e285a0c2d3f619d99b5a8a5cd7b127271ce86701f1d952 |
| workbench/ab5-workbench | ab5 | 7 | 8 | 19 | f55918b9e904720190e17dc3e29e487c9425bf9883f32dc8f310c1d1a77d9d98 |
| workbench/ab5-workbench_add | ab5 | 3 | 3 | 8 | b4eb49cebf8e6c6ec305ac797f45d093b3711e14ee2805d17bbc74a940f529dd |
| workbench/ab5-workbench_upgrade | ab5 | 1 | 2 | 5 | 7d71964ab7dac9ca049655b259788157b0a6791ae281966899b4d5d29e55a809 |
| workbench/ab5-workbench_retry | ab5 | 1 | 2 | 2 | 97eb8ec8eb078f4c04a8ada8f386ad53bd8d4296bca6cf6e651166c3bfc7cf7a |
| workbench/ab5-workbench_sessions | ab5 | 12 | 13 | 29 | 915ae99c99ac86bd86e8e062a2c0059b94ee5f5bc4a219095d638a8d5270cdd3 |
| workbench/ab5-workbench_menu | ab5 | 1 | 1 | 7 | 6f49eec971eb1977828c0a1fc97ef4f92314a71a3cccc440673c6ed514187fdd |
| workbench/ab5-workbench_recovery | ab5 | 4 | 4 | 12 | fba1fd3d0ed727f060163b3d26e3261b8e1999aeb9b0886f691c52251e12dc41 |
| workbench/ab5-workbench_rar | ab5 | 5 | 6 | 20 | 639db843efb07122da85b40faa8fe80c14417f26a0e58acd48a877067b1afd66 |
| workbench/ab5-workbench_digests | ab5 | 5 | 5 | 17 | acf67fe105ed5cfcc2a3d50c2b94f8438feb9e15c577edd3f47e247702caeab2 |
| workbench/ab5-workbench_tools | ab5 | 5 | 5 | 26 | 82f8236fb67481e7e6b92444d7086f4508eea2fef094016675c7f4169f58042d |
| workbench/parallel-01 | 并行调试版 | 4 | 4 | 8 | ea62d813f25f1f5973f9d1417b6f9cab20cecdf4f55faa763761b4faa40e3bf5 |
| workbench/d3d-02-workbench_parallel | 构建验证版 | 4 | 4 | 9 | 3b279dbd8268b565f1e5fad6b1d0a12e0d204c4bdd82395aaf1c1e9a46e05830 |
| workbench/d3d-02-workbench_windows | 构建验证版 | 4 | 5 | 11 | ddc807ad402d33002c447baa20fc01538a9fcd5431b3b7cab59ca982bfac18e7 |
| workbench/d3d-02-workbench_create | 构建验证版 | 1 | 1 | 6 | f54ec174891528e0bd63385405d2841fb158dcf7245290a75f22b505bc9021fa |
| workbench/d3d-02-workbench_retry | 构建验证版 | 1 | 2 | 2 | db3530771fb02f5c275c10ef442c32f6b19095843c95d800435b5b8b899eb8d2 |
| workbench/d3d-02-workbench_add | 构建验证版 | 3 | 3 | 8 | 639b2038549207e17584de0bef2913c878bc53caad24fda2527f04abb63b824a |
| workbench/d3d-02-workbench_menu | 构建验证版 | 1 | 1 | 7 | 0cb24580159e7f0b31a2e57a23d2df483ea1b7b54239112b61ce67f8ba331fb8 |
| workbench/d3d-02-workbench_options | 构建验证版 | 19 | 25 | 60 | c24c325db940a4f68c39f018e277c8dcbc839803c242be9baf50a79b117aea6e |

复核索引使用下列命令。PNG 会逐个解码，检测空画面和文件改动。索引检查无法取代界面目视审阅与临时文件结果核对。

    python -B -X utf8 scripts/native-bench/audit_workbench.py --pixels --index docs/native/ab-workbench-5.md

重新启动独立测试时使用新的输出路径。

    python -B -X utf8 scripts/native-bench/workbench_parallel.py --exe $exe --out evidence/workbench/parallel-next
    python -B -X utf8 scripts/native-bench/workbench_options.py --exe $exe --out evidence/workbench/options-next

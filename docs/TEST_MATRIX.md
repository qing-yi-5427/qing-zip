# 测试矩阵

针对当前提交的结果见 [Windows 回归运行](https://github.com/qing-yi-5427/qing-zip/actions/workflows/windows-ci.yml)。本地从仓库根目录运行，环境和基础命令见[贡献指南](../CONTRIBUTING.md)。

| 范围 | 入口 | 核对内容 |
| --- | --- | --- |
| x64 运行时与前端 | `python scripts/verify-runtime.py`、`node --test obz-gui/tests/*.cjs` | 随包组件与来源清单一致，任务、密码、选择、创建参数及键盘操作回归 |
| 手动检查更新 | `node --test obz-gui/tests/update-check.cjs`、`./scripts/check-desktop-job-units.ps1`、下方主菜单回归 | 在离线测试中核对版本顺序、仅接受正式版、响应大小、固定网址、发布页和接口的版本匹配、限流回退、错误与重试、合并请求和关闭窗口。联网验收时在「设置」手动检查，核对 GitHub 最新正式版，确认同版或较新本地版本不提示下载。 |
| 主菜单与右键 | `python scripts/check-command-menu.py --exe <qing-zip.exe> --out <新目录>` | 在私有桌面检查键盘、悬停、文件选择、缩放与高对比度模拟、视图记忆、只读格式和分卷。依赖 pywin32、Playwright。 |
| ZIP、7z、RAR 互读 | [普通文件对照](../scripts/compare-common-extraction.py)、[格式互读](../scripts/check-archive-interop.py) | 独立工具解压到空目录，比较相对路径、完整文件内容及原包哈希 |
| 原包与选区 | [日常回归](../scripts/check-daily-archive-regressions.ps1)、[改动保护](../obz-rs/tests/reviewed_operations.rs) | 同名换包、替换后续卷、选项缺失、根目录标记、同包跨目录复制和混合编码写回。拒绝时核对当前原件 |
| 异构来源 | [兼容性矩阵](../scripts/check-release-compatibility.py) | Windows tar 创建的 ZIP、拼接 GZip、压缩 TAR、旧编码和加密分卷，比较独立工具的清单和内容 |
| 选取与线程 | [选择和批量写盘](../scripts/check-ordinary-selection.py) | 跳过、改名、替换只暂存应写文件，未选块损坏仍报错。指定 `--loops 3` 增加 64 MiB 样本及独立计时轮次 |
| WebView 交互 | [日常使用](../scripts/check-daily-desktop.py)、[选区和布局](../scripts/check-reviewed-desktop.py) | 用 `--exe` 指定已打包程序、`--out` 指定回执目录。独立桌面验证搜索、改名、批量替换、编码、焦点和 780 × 620 布局。末项损坏时核对已保留的每个文件和重试范围 |
| 深度解压、冲突与分卷 | [归档集成测试](../obz-rs/tests)、[深度解压说明](deep-extraction.md) | 首卷和嵌套归档、密码续接、同名文件选择、部分失败时的源与目标 |
| 一键解压与密码本 | 关闭已有 qing-zip 窗口后执行 `python scripts/check-quick-extraction.py --exe <qing-zip.exe> --out <新目录>` | 用私有桌面、临时用户目录及测试密码本检查不同层密码、目录解锁、ZIP 文本预览、无匹配项续接、关闭后重启、同名目录和原包哈希。依赖 pywin32 与 Playwright。使用保留原包的启动参数，不改用户右键菜单。 |
| 一键解压与回收站 | [Windows 回归的回收站验收](../scripts/check-hosted-recycle.py) | 仅在一次性 GitHub 托管 Windows 桌面注册测试入口。调用 Shell 菜单处理嵌套 ZIP，检查默认回收、还原哈希、切换保留及移除入口。 |
| 桌面批量解压 | [真实窗口测试](../scripts/check-batch-extract-desktop.py)、[继续任务](../scripts/check-batch-resume-desktop.py) | 从界面启动、停止、继续，检查每项结果与目标目录 |
| 桌面任务与系统入口 | `./scripts/check-desktop-job-units.ps1` | 按 Cargo 输出将测试程序与两个助手放进同一临时目录，覆盖任务互斥、分卷 7z 与 ZIP 校验复用、密码本和右键入口。完成后清理临时文件。 |
| 标签页并行解压 | `python scripts/check-parallel-extraction.py --exe <qing-zip.exe> --out <新目录>` | 关闭已有窗口后，在私有桌面用两个独立任务的后台状态证明时间重叠。检查新标签、取消其中一个、重叠目标改选、原包哈希与所有输出文件内容。依赖 pywin32 和 Playwright。 |
| 多选压缩与打开方式 | [Windows 回归](../.github/workflows/windows-ci.yml) 和 [安装升级验收](../.github/workflows/nsis-upgrade-acceptance.yml) 调用[系统入口测试](../scripts/check-hosted-explorer.py) | 仅在一次性 GitHub 托管 x64 Windows 运行。枚举系统推荐应用，调用文件、目录和两种混选顺序的真实 Shell 命令，在测试接收窗口核对转发分组及路径。检查默认应用和注销结果。 |
| Windows Explorer | [组件与调用说明](../qing-shell/README.md) | 原生菜单转交、选择范围、注册和注销的适用条件 |
| 大文件 ZIP64 | [读取成员](../scripts/zip64/member.py)、[选择靠后的成员](../scripts/zip64/offset.py)、[创建和追加](../scripts/zip64/writer.py) | 需要时显式运行，生成样本、核对完整文件内容，临时卷至少预留 24 GiB |

记录执行结果时使用 PASS、FAIL、SKIP、BLOCKED、NOT RUN，并注明跳过或阻塞原因。每个任务使用独立临时目录。截图、日志和回执附在该 PR 或 Actions 构件里。

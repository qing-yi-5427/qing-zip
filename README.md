# qing-zip

**Windows x64 本地压缩工具，桌面界面由纯 Rust 和 GPUI 构建。** 收到一整包资料，先在包里搜文件，按空格预览，再只解出需要的几项。要发给别人，也能直接创建、分卷和检查压缩包。

[下载稳定版](https://github.com/qing-yi-5427/qing-zip/releases/latest) · [官网与使用指南](https://qingzip.qyvega.top/) · [历史版本](https://github.com/qing-yi-5427/qing-zip/releases) · [提交问题](https://github.com/qing-yi-5427/qing-zip/issues) · [私密报告安全问题](https://github.com/qing-yi-5427/qing-zip/security/advisories/new)

![qing-zip 原生工作台中已选中“快速入门.md”，可直接点右上角“解压选中”](assets/screenshots/native-workbench.png)

## v0.20.11 的原生桌面体验

- **无需 WebView2。** 从主窗口到快捷解压窗口，界面都由 Rust 和 GPUI 直接绘制。可以从资源管理器拖入压缩包，也可以用 Windows 文件选择器打开。
- **在大包里接着找。** 列表按可见范围绘制，搜索和排序在后台进行。清除搜索后能回到原来的浏览位置。[十万项 ZIP 的实测记录](https://github.com/qing-yi-5427/qing-zip/blob/v0.20.11/docs/native/large-list.md)涵盖检索、目录跳转和跨屏选取。
- **同时处理多个包。** 一个标签加载时可以切到另一个标签。任务保留各自的来源和目标位置，切换标签后仍能从“任务”查看结果。

## 开始使用

| 你想做什么 | 从哪里开始 |
| --- | --- |
| 收到一个压缩包 | 拖进主页，或按 **Ctrl+O** 打开。只能拿到路径时用 **Ctrl+L**。 |
| 只取几个文件 | 按 **Ctrl+F** 搜索，检查范围，选中目标，再点“解压选中”。先看预计位置和同名文件处理方式。 |
| 看一下内容 | 选中支持的文本或图片，按 **空格**。双击内层压缩包会打开新标签。 |
| 整理一批压缩包 | 打开“批量处理”。想逐层展开包内的压缩包时选深度解压，先确认层数、数量和磁盘空间限制。 |
| 把资料发给别人 | 按 **Ctrl+N** 新建压缩包。普通 ZIP 适合在不同软件间交换。分卷压缩后请一起发送所有分卷。 |
| 核对收到的内容 | 打开归档后按 **Ctrl+T** 做完整性检查，或从工具箱打开文件校验值与 SHA-256 清单核对。 |
| 遇到中断或冲突 | 先在任务详情确认原件、目标目录和保留的结果。需要继续处理时，保留恢复目录或编辑副本。 |

## 安装或换版

**0.20.11 快捷解压**　允许回收原包时，程序在排队前记录原件，开工前再核对。原件变了就停下。打开“管理队列”可为指定等待项保留原包，也可一次保留全部。当前任务和以后新增的任务不受影响。

**双栏返回和进度**　在包根目录按 Backspace、Alt+↑ 或点“上一级”回到本地。传送时可以看到当前阶段、数量和文件名，在“详情”里可以核对原先选择的来源、目标和同名策略。

**0.20.9 双栏传送**　取消复制后可以查看已写入的文件数。如果最后一个文件已写入但尚未完成复验，打开“详情”即可找到需要核对的目标路径。

**0.20.8 管理解压队列**　点快捷解压窗口的“管理队列”，按文件名和所在目录找到误加的压缩包，点“移出”即可。其他等待项仍按原顺序处理，移出不会删除原包。

**命令行解压**　路径含空格时请加引号，例如 `qzip extract sample.zip "My Files"`。从 0.20.8 开始，解压命令收到多余的位置参数会返回错误，不写入目标目录。

**0.20.7 重装后自动清理旧组件**　如果旧版卸载后仍有 `runtime/python/libcrypto-3.dll` 等已知组件，安装器会核对路径和 SHA-256，安装成功后自动删除匹配项。安装失败时尝试原位恢复。请保留无法核实的文件。小窗口中，调整窗口大小后也能看到正在输入的密码框。

**0.20.5 改善旧 ZIP 文件名识别**　一键解压和深度解压会逐包识别文件名编码。如果名称仍不对，可以先打开压缩包，在“压缩包更多操作”中选择“文件名编码…”，预览后应用，再解压。

**0.20.4 修复文件选择窗口**　解决点击打开、选择文件夹或另存为后没有弹窗的问题。按 **F6** 打开双栏管理，可以把选中项拖到另一栏的文件列表，核对目标目录和同名处理方式后再确认复制。拖动时按 Esc 取消。

**0.20.3 支持分批添加**　在“选择处理方式”清单里继续拖入或粘贴文件。重复来源沿用已选操作，新文件按顺序排在末尾。正在识别追加文件时按 Esc，只取消这一批。

**0.20.2 快捷方式修复**　旧版快捷方式即使没有安装记录，只要目标和启动方式符合预期，安装器也会保留并继续使用。卸载时不会删除这些旧入口。自定义参数、其他程序或无法核实的同名入口仍会保留并提示。

**0.20.1 升级修复**　从已登记的 0.18.0 升级时，安装器会核对旧主程序，并按路径和 SHA-256 识别更早版本遗留的 Python 组件，包括 `runtime/python/libcrypto-3.dll`。这些组件与主程序一起更新，升级失败时一并回滚。无法确认来源的组件仍会阻止覆盖，请保留原件。

下载同一版本的 Windows x64 安装包或便携版和对应的 `.sha256` 文件。在下载目录用 PowerShell 核对文件，确认与可信来源提供的摘要相同。

~~~powershell
Get-FileHash -Algorithm SHA256 -LiteralPath '.\qing-zip-0.20.11-portable.zip'
~~~

- **便携版**　把 ZIP 完整展开到一个新目录，运行 `qing-zip.exe`。保留随包程序、引擎、资源和许可证的相对位置。
- **安装版**　先关闭正在运行的任务和编辑器，按安装向导提示操作。可选项用于添加入口，升级时未勾选不会移除已有入口。Windows 的默认应用选择仍由用户决定。
- **从 0.18.0 升级**　先阅读[换版说明](https://github.com/qing-yi-5427/qing-zip/blob/v0.20.11/docs/native/v0.20.md)。便携版和安装版共用当前账户的资料，打开归档就可能保存新版偏好。请先备份。使用右键一键解压前，先在“设置 → 资源管理器右键菜单”核对“保留初始压缩包”。此前明确选择的成功后回收可能继续生效，完成后不再询问。
- **兼容性**　常见的 ZIP、7z、RAR、TAR 及多种流式格式各有不同的读写能力。具体以工具箱中的“格式支持”为准。遇到分卷请保留整组文件。RAR 恢复需要相应的恢复记录或恢复卷。

## 进阶使用和问题反馈

- [解压位置与选择范围](https://github.com/qing-yi-5427/qing-zip/blob/v0.20.11/docs/native/extraction-location.md) · [深度解压](https://github.com/qing-yi-5427/qing-zip/blob/v0.20.11/docs/deep-extraction.md) · [批量与恢复](https://github.com/qing-yi-5427/qing-zip/blob/v0.20.11/docs/native/batch.md)
- [嵌套归档与编辑副本](https://github.com/qing-yi-5427/qing-zip/blob/v0.20.11/docs/native/sessions.md) · [修复与救援](https://github.com/qing-yi-5427/qing-zip/blob/v0.20.11/docs/archive-recovery.md) · [校验和分割合并](https://github.com/qing-yi-5427/qing-zip/blob/v0.20.11/docs/native/checksum-parts.md)
- [文件关联与右键菜单](https://github.com/qing-yi-5427/qing-zip/blob/v0.20.11/docs/native/format-associations.md) · [密码本](https://github.com/qing-yi-5427/qing-zip/blob/v0.20.11/docs/native/passwords.md) · [故障与敏感问题](https://github.com/qing-yi-5427/qing-zip/blob/v0.20.11/SECURITY.md)

反馈时请注明软件版本、Windows 版本、文件格式与复现步骤。可以用合成文件复现时，优先提供最小示例。不要提交私人文件、密码、未脱敏路径或完整配置。

## 源码和验证

在 [当前源码](https://github.com/qing-yi-5427/qing-zip/tree/main) 中，`native` 是桌面应用，`native-model` 管理浏览状态，`qzip-gui` 和 `qzip-rs` 分别提供桌面服务和归档引擎。界面无需 Tauri、WebView2 或 JavaScript。归档处理仍使用第三方组件，部分格式需要随包提供的辅助程序或精简 Python 环境。

桌面入口为 `qing-zip.exe`，命令行入口为 `qzip.exe`。升级时请同步修改脚本里的命令名。后台任务使用 `qzip-worker.exe`，ZPAQ 辅助程序为 `runtime/zpaq/qzip-zpaq.exe`。

- [Windows x64 构建和打包](https://github.com/qing-yi-5427/qing-zip/blob/v0.20.11/docs/native/packaging.md) · [代码贡献](https://github.com/qing-yi-5427/qing-zip/blob/v0.20.11/CONTRIBUTING.md) · [设计与技术决策](https://github.com/qing-yi-5427/qing-zip/blob/v0.20.11/docs/native/decisions.md)
- [0.20.11 验收记录](https://github.com/qing-yi-5427/qing-zip/blob/v0.20.11/docs/native/v0.20-results.md) · [功能迁移清单](https://github.com/qing-yi-5427/qing-zip/blob/v0.20.11/docs/native/parity.md) · [同机测试与进度](https://github.com/qing-yi-5427/qing-zip/blob/v0.20.11/docs/native/README.md) · [许可核对](https://github.com/qing-yi-5427/qing-zip/blob/v0.20.11/docs/native/notices.md)

原创代码使用 [MIT 许可](LICENSE)。[第三方引擎与依赖](https://github.com/qing-yi-5427/qing-zip/blob/v0.20.11/licenses/THIRD-PARTY-NOTICES.txt)按各自授权提供。随包的 `licenses` 目录含许可原文和来源。另附引擎源码包。完整应用从同版本项目源码构建。

[0.18.0 的功能说明](https://github.com/qing-yi-5427/qing-zip/blob/v0.20.11/docs/legacy/README.md)与旧版截图仍可查阅，包括[浅色工作台](assets/screenshots/workspace.png)、[深色工作台](assets/screenshots/workspace-dark.png)和[设置](assets/screenshots/settings.png)。

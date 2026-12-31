# qing-zip

**Windows x64 本地压缩工具，桌面界面由纯 Rust 和 GPUI 构建。** 收到一整包资料，先在包里搜文件，按空格预览，再只解出需要的几项。要发给别人，也能直接创建、分卷和检查压缩包。

[下载稳定版](https://github.com/qing-yi-5427/qing-zip/releases/latest) · [官网与使用指南](https://qingzip.qyvega.top/) · [历史版本](https://github.com/qing-yi-5427/qing-zip/releases) · [提交问题](https://github.com/qing-yi-5427/qing-zip/issues) · [私密报告安全问题](https://github.com/qing-yi-5427/qing-zip/security/advisories/new)

![qing-zip 原生工作台中已选中“快速入门.md”，可直接点右上角“解压选中”](assets/screenshots/native-workbench.png)

## 原生桌面体验

- **无需 WebView2。** 从主窗口到快捷解压窗口，界面都由 Rust 和 GPUI 直接绘制。可以从资源管理器拖入压缩包，也可以用 Windows 文件选择器打开。
- **在大包里接着找。** 列表按可见范围绘制，搜索和排序在后台进行。清除搜索后能回到原来的浏览位置。[十万项 ZIP 的实测记录](https://github.com/qing-yi-5427/qing-zip/blob/v0.20.15/docs/native/large-list.md)涵盖检索、目录跳转和跨屏选取。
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

## v0.20.15 操作提示

- **命令行按项解压**　使用 `qzip extract share.zip out --include report.txt`。JSON 请求使用 `options.selected`。旧版本可能忽略 `--name` 或 `inputs`，把整个包解出来。新版会在写入前指出错误。[查看命令行示例](https://github.com/qing-yi-5427/qing-zip/blob/v0.20.15/docs/native/portable.md)
- **连续勾选**　在归档里，从一个复选框按住鼠标左键拖到另一项，沿列表顺序连续勾选或取消勾选。往回拖可以缩短范围，松手前按 Esc 可恢复原先的选择。从文件名起拖仍可拖出文件。
- **选择同类型**　选中 `资料.7z.001` 后，从“选中项的更多操作”打开“更多选择”，可选中当前列表里的 7z 分卷。ZIP 分卷和普通的 `.001` 文件会分开处理。`.tar.gz` 和单独的 `.gz` 也分开。要按末尾编号选择，请使用“按名称选择”并输入 `*.001`。
- **双栏传送**　按 **F6** 打开双栏，把文件拖到另一侧，核对目标和同名处理方式，按 Esc 可以取消。确认期间，若选中的本地文件或文件夹内的子项被改写或替换，程序会停止传送并提示重新选择。单个普通文件复制或解压成功后，完成提示显示实际文件名。单个文件的完整路径在“详情”里。一次传送至多 32 个普通文件，全部成功并能核对结果时，可点“定位结果”选中这批文件。选了“保留两份”也能找到新副本。如果其中一个文件已被替换，程序会提醒你核对目标文件夹。
- **用键盘核对结果**　在双栏文件列表中按 Shift+F10，选择“操作详情”或“定位结果”。大文件复制和写后复验分开显示进度，结果以完成提示为准。
- **包内重命名**　按 **F2** 后输入包内名称。文件名末尾多了空格或英文句点时，窗口会保留草稿并提示原因。修改成功后请等待目录自动刷新。
- **生成 ISO**　窗口会显示整理源文件、生成镜像、保存镜像等阶段和已用时间。取消任务与生成超时有各自的提示。

## 安装或换版

下载同一版本的 Windows x64 安装包或便携版和对应的 `.sha256` 文件。在下载目录用 PowerShell 核对文件，确认与可信来源提供的摘要相同。

~~~powershell
Get-FileHash -Algorithm SHA256 -LiteralPath '.\qing-zip-0.20.15-portable.zip'
~~~

- **便携版**　把 ZIP 完整展开到一个新目录，运行 `qing-zip.exe`。保留随包程序、引擎、资源和许可证的相对位置。
- **安装版**　先关闭正在运行的任务和编辑器，按安装向导提示操作。可选项用于添加入口，升级时未勾选不会移除已有入口。Windows 的默认应用选择仍由用户决定。
- **从 0.18.0 升级**　先阅读[换版说明](https://github.com/qing-yi-5427/qing-zip/blob/v0.20.15/docs/native/v0.20.md)。便携版和安装版共用当前账户的资料，打开归档就可能保存新版偏好。请先备份。使用右键一键解压前，先在“设置 → 资源管理器右键菜单”核对“保留初始压缩包”。此前明确选择的成功后回收可能继续生效，完成后不再询问。
- **兼容性**　常见的 ZIP、7z、RAR、TAR 及多种流式格式各有不同的读写能力。具体以工具箱中的“格式支持”为准。遇到分卷请保留整组文件。RAR 恢复需要相应的恢复记录或恢复卷。

旧版卸载后重装时，安装器会按路径和 SHA-256 确认遗留的 Python 组件，包括 `runtime/python/libcrypto-3.dll`。只清理已核实的旧组件，失败时尝试回滚。无法确认的组件请保留并移出安装目录。旧版快捷方式符合预期时可以继续使用，卸载不会删除由用户创建的入口。

## 常用操作

- **管理队列**　快捷解压排队时可移出误加的任务，或指定单项、全部等待项保留原包。当前任务和之后新增的任务不受影响。即使选择保留原包，开始解压时也会再次核对入队时的文件。若同一路径下的文件已被替换，请重新选择。
- **双栏返回与取消**　在压缩包根目录点“回到本地”（窄窗口显示 ↑），也可以按 Backspace 或 Alt+↑。中途取消后，在“详情”核对原先的来源、目标、同名策略和需要核对的输出。
- **旧 ZIP 文件名**　如果名称显示不对，在“压缩包更多操作”中选择“文件名编码…”，预览后应用，再解压。
- **分批添加**　在“选择处理方式”中继续拖入或粘贴文件。重复来源沿用已选操作，新文件按顺序排在末尾。识别追加文件时按 Esc，只取消这一批。
- **命令行解压**　路径含空格时请加引号，例如 `qzip extract sample.zip "My Files"`。多余的位置参数会让命令停止，不会写入目标目录。

## 命令行

在程序目录打开 PowerShell，按需修改路径。以下命令分别新建 ZIP、查看清单、校验和只解压一项。

```powershell
.\qzip.exe create .\share.zip .\report.txt .\notes.txt
.\qzip.exe list .\share.zip
.\qzip.exe test .\share.zip
.\qzip.exe extract .\share.zip .\out --include report.txt --overwrite skip
```

- 按清单中的完整包内路径填写 `--include`，多项可重复。它只适用于 `extract` 和 `salvage-zip`。清单里 `size_known` 为 `false` 表示大小未知。
- `extract` 遇到同名文件默认报错。可用一次 `--overwrite` 选择 `skip` 跳过、`rename` 保留两份或 `overwrite` 覆盖。
- **`add` 会更新包内同名文件**，不支持 `--overwrite`。仅打包部分文件时，请给 `create` 或 `add` 传入具体文件路径，传目录会包含其内容。含空格的路径请加引号。

## 进阶使用和问题反馈

- [解压位置与选择范围](https://github.com/qing-yi-5427/qing-zip/blob/v0.20.15/docs/native/extraction-location.md) · [深度解压](https://github.com/qing-yi-5427/qing-zip/blob/v0.20.15/docs/deep-extraction.md) · [批量与恢复](https://github.com/qing-yi-5427/qing-zip/blob/v0.20.15/docs/native/batch.md)
- [嵌套归档与编辑副本](https://github.com/qing-yi-5427/qing-zip/blob/v0.20.15/docs/native/sessions.md) · [修复与救援](https://github.com/qing-yi-5427/qing-zip/blob/v0.20.15/docs/archive-recovery.md) · [校验和分割合并](https://github.com/qing-yi-5427/qing-zip/blob/v0.20.15/docs/native/checksum-parts.md)
- [文件关联与右键菜单](https://github.com/qing-yi-5427/qing-zip/blob/v0.20.15/docs/native/format-associations.md) · [密码本](https://github.com/qing-yi-5427/qing-zip/blob/v0.20.15/docs/native/passwords.md) · [故障与敏感问题](https://github.com/qing-yi-5427/qing-zip/blob/v0.20.15/SECURITY.md)

反馈时请注明软件版本、Windows 版本、文件格式与复现步骤。可以用合成文件复现时，优先提供最小示例。不要提交私人文件、密码、未脱敏路径或完整配置。

## 源码和验证

在 [当前源码](https://github.com/qing-yi-5427/qing-zip/tree/main) 中，`native` 是桌面应用，`native-model` 管理浏览状态，`qzip-gui` 和 `qzip-rs` 分别提供桌面服务和归档引擎。界面无需 Tauri、WebView2 或 JavaScript。归档处理仍使用第三方组件，部分格式需要随包提供的辅助程序或精简 Python 环境。

桌面入口为 `qing-zip.exe`，命令行入口为 `qzip.exe`。升级时请同步修改脚本里的命令名。后台任务使用 `qzip-worker.exe`，ZPAQ 辅助程序为 `runtime/zpaq/qzip-zpaq.exe`。

- [Windows x64 构建和打包](https://github.com/qing-yi-5427/qing-zip/blob/v0.20.15/docs/native/packaging.md) · [代码贡献](https://github.com/qing-yi-5427/qing-zip/blob/v0.20.15/CONTRIBUTING.md) · [设计与技术决策](https://github.com/qing-yi-5427/qing-zip/blob/v0.20.15/docs/native/decisions.md)
- [0.20.15 验收记录](https://github.com/qing-yi-5427/qing-zip/blob/v0.20.15/docs/native/v0.20-results.md) · [功能迁移清单](https://github.com/qing-yi-5427/qing-zip/blob/v0.20.15/docs/native/parity.md) · [同机测试与进度](https://github.com/qing-yi-5427/qing-zip/blob/v0.20.15/docs/native/README.md) · [许可核对](https://github.com/qing-yi-5427/qing-zip/blob/v0.20.15/docs/native/notices.md)

原创代码使用 [MIT 许可](LICENSE)。[第三方引擎与依赖](https://github.com/qing-yi-5427/qing-zip/blob/v0.20.15/licenses/THIRD-PARTY-NOTICES.txt)按各自授权提供。随包的 `licenses` 目录含许可原文和来源。另附引擎源码包。完整应用从同版本项目源码构建。

[0.18.0 的功能说明](https://github.com/qing-yi-5427/qing-zip/blob/v0.20.15/docs/legacy/README.md)与旧版截图仍可查阅，包括[浅色工作台](assets/screenshots/workspace.png)、[深色工作台](assets/screenshots/workspace-dark.png)和[设置](assets/screenshots/settings.png)。

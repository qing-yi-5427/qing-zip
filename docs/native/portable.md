![qing-zip](assets/qing-zip.png)

# qing-zip {{VERSION}} · Windows x64

打开、检查和整理压缩包，也能把文件夹打包给别人。将便携包完整解压到一个新目录，运行 `qing-zip.exe`。主窗口、浏览和任务窗口均为原生界面，无需安装 WebView2。

**从旧版试用前请注意**　便携版和安装版共用当前账户的偏好、密码本和历史。打开压缩包时，保存历史也可能保存新版偏好。之后若在旧版改过设置，回到新版请手动核对。

## 开始使用

- **浏览压缩包**　把压缩包拖到主页，或按“打开压缩包”。双击目录进入下一层。要查看压缩包中的另一个压缩包，双击它，新标签会保留外层位置。
- **解压文件**　“解压到”可以先选择范围、目录和同名文件的处理方式。检查“预计位置”后再启动。只需要其中几项时，先在列表中选中它们。筛选列表本身不会选中搜索结果。
- **创建和分享**　点“新建压缩包”，选择文件和文件夹。与不熟悉的系统交换时可先用 ZIP。创建后先看检查结果，再分享完整的压缩包或全部分卷。
- **找回结果**　从“任务”查看写出位置和错误详情。失败或取消时，先查看已保留的文件和原包状态。需要恢复时，保留对应的工作目录。
- **核对和修复**　“工具箱”提供文件校验值、SHA-256 清单、分割与合并、批量处理和归档恢复等入口。

## 从旧版切换

1. 先结束正在运行的任务，完成外部编辑保存和内层压缩包写回。保留旧版、原包和需要继续处理的恢复目录，再关闭旧程序。
2. 便携版放到新目录中，不要覆盖旧版文件。第一次启动会优先读取已有原生设置。在没有原生配置时，程序会尝试从当前账户的旧版资料中导入可识别的偏好。遇到只读或导入提示，请保留旧资料并检查原因。
3. 在“设置”里确认主题、解压方式、同名文件处理和操作结束后的选项。工作台按本次选择处理覆盖和回收。需要密码时，手动输入或从密码本选取一条已知记录。该版本没有口令猜测工具。
4. 先在“设置 → 资源管理器右键菜单”检查“保留初始压缩包”。曾明确选择成功后回收时，右键一键解压全部成功并通过复核后可能直接回收原包，不再询问。希望保留原包时，请先开启保留选项。
5. 用副本做一次创建、检查和解压，再决定是否切换日常使用的打开方式。若改用安装版，向导中未勾选的已有入口仍会保留。遇到无法确认版本的提示，请保留旧目录并核对安装来源。

## 命令行

在程序目录打开 PowerShell，按需修改路径。以下命令分别新建 ZIP、查看清单、校验和只解压一项。

```powershell
.\qzip.exe create .\share.zip .\report.txt .\notes.txt
.\qzip.exe list .\share.zip
.\qzip.exe test .\share.zip
.\qzip.exe extract .\share.zip .\out --include report.txt --overwrite skip
```

- 用 `qzip json` 解压指定项目时，将包内路径放在 `options.selected` 数组中，例如 `{"operation":"extract","path":"share.zip","dest":"out","options":{"selected":["report.txt"]}}`。省略该选项或传入空数组表示解压整个包。空字符串不能作为项目名。
- 从 0.20.15 起，解压时传入 `--name` 或在 JSON 中用 `name`、`inputs` 指定项目会在写入前报错。`options` 中未识别的 JSON 字段也会被拒绝。旧版可能忽略这些参数并解压整个包。
- 按清单中的完整包内路径填写 `--include`，多项可重复。它只适用于 `extract` 和 `salvage-zip`。清单里 `size_known` 为 `false` 表示大小未知。
- `extract` 遇到同名文件默认报错。可用一次 `--overwrite` 选择 `skip` 跳过、`rename` 保留两份或 `overwrite` 覆盖。
- **`add` 会更新包内同名文件**，不支持 `--overwrite`。仅打包部分文件时，请给 `create` 或 `add` 传入具体文件路径，传目录会包含其内容。含空格的路径请加引号。

## 核验文件

在保存压缩包的目录中打开 PowerShell，比较下列命令显示的 SHA-256 与同名 `.sha256` 文件及可信来源提供的摘要。

~~~powershell
Get-FileHash -Algorithm SHA256 -LiteralPath '.\qing-zip-{{VERSION}}-portable.zip'
~~~

## 随包资料

- 保持 `qing-zip.exe`、命令行程序 `qzip.exe`、任务进程 `qzip-worker.exe`、`assets` 和 `runtime` 的相对位置不变。部分格式使用 7-Zip、NanaZip、ZPAQ 及自带的精简 Python 运行时。
- 查阅[深度解压](docs/deep-extraction.md)和[归档修复](docs/archive-recovery.md)了解限制和保存规则。[问题反馈](SECURITY.md)说明如何提供脱敏信息。
- 原创代码采用 [MIT 许可](LICENSE)。其他组件的许可和来源见[第三方清单](licenses/THIRD-PARTY-NOTICES.txt)。Rust 依赖的许可原文在 `licenses/rust-notices.zip` 中。对应引擎的源码单独打包为 `qing-zip-{{VERSION}}-engine-sources.zip`。另见[构建和验证](CONTRIBUTING.md)。

# 0.20.0 第 23 轮的格式、命令行与源码复核

使用[本轮已核对的四份交付物](ab-workbench-23.md)。旧版为主线 `e3aa609c` 对应的 0.18.0 x64，新版为 `b65ec44b0b63187725c64eb9fd0fd5d77918b04c`。本文记录功能与来源，耗时另见[三批性能实测](ab23-classic-performance.md)。这些检查使用本机已备好的工具与依赖，不代表空白系统可以离线构建。

## 不同程序能否互读

[普通归档互读](../../scripts/native-bench/ordinary_interop.py)用两版 qing-zip 和独立程序分别创建样本。每份都由新旧 qing-zip 列表、测试、解出全部及只解所选。核对预期目录结构与文件内容，选解不能多出其他文件。再次检查源树及归档标识、大小、修改时间和摘要，分卷逐个检查。

| 格式 | 三方创建后互读 | 额外读取 |
| --- | ---: | --- |
| ZIP | 3/3 | Windows tar、7-Zip、Python CRC |
| 7z、TAR | 6/6 | Windows tar、7-Zip |
| tar.gz、tar.xz、tar.bz2、tar.zst | 12/12 | Windows tar |
| 分卷 ZIP、分卷 7z | 6/6 | 7-Zip |

共 27 组、277 次程序调用。Windows tar 3.8.9 读了 21 份，独立 7-Zip 26.00 读了 15 份，Python 检查了 3 份 ZIP。两种分卷均为 65,536 字节一卷，要求至少两卷且编号连续。独立工具只覆盖表中格式。缺卷、加密、同名覆盖、自解包执行及文件系统特殊语义均不在此表范围内。

## 升级后现有脚本能否继续用

[命令行检查](../../scripts/native-bench/compare_cli.py)对两份完整便携目录各执行 18 个预先列明的请求。每端 9 次成功、9 次预期的错误返回。按 UTF-8 解码，核对退出码、标准输出、标准错误、JSON 内容与工作目录。5 个普通输入文件在每次调用后复查，身份、时间、大小及摘要均未改变。

- **14 组完全相同**。包括默认及指定算法、文件名中的空格和中文、`--` 分隔、由两个连字符开头的文件名、空文件、重复参数及次序、标准输入与请求文件的优先级、非法数值及错误 JSON。校验值独立计算。
- **4 组文本变化**。无参数、`--help`、`-h` 及未知命令均包含帮助。0.18.0 的 1,772 字节帮助在新版变为 1,702 字节。去掉旧版与 P06 对应的一行后，剩余字节完全相同。未知命令仍返回 1 并输出同一错误前缀。不能依赖旧版帮助的固定行号或该功能。新版支持手动填写已知密码与选取密码本条目。
- 初检以全部字节相同为条件，得到 14/18。对照两份源码的完整帮助后，检查程序固定两种完整文本及移除那一行的摘要，单独验证仅这一处删除。三次后续复查中，各版本自己的 18 组退出码与两条输出流的摘要均和首轮相同。最终脚本还固定了全部用例名、顺序和数量。

## 从交付源码另起目录编译

[独立构建检查](../../scripts/rebuild-native-source.py)把已核准的源码 ZIP 解到新目录，确认 Git 看不到父工作区，没有既有 `native/target`。每次从头执行 `scripts/build-native.py --build-only --offline`。项目源包含 2,817 个文件，核对 43 份组包输入、757 份编译来源、504 个依赖版本、编译参数、运行时及 NSIS v3.11。分别组装临时便携包，核对 PE 安全选项和导入、图标、授权文件及文件集合。两次都通过 ZIP 和 7z 的往返、冲突和截断输入检查。没有启动安装器，也没有另行生成安装介质。

**两次均能构建，均不满足逐字节复现。** 66 个文件中的 63 个与交付包一致，下面 3 个 EXE 摘要均有变化。第二次复查还记录了原始 COFF 时间字段与文件长度。主程序大小增加了 9,728 字节，不能把差异全部归因于时间戳。升级验证和交付仍以原始包及摘要为准。两次重编的临时文件均已自动清理。

| 文件 | 原始字节 | 第二次重编字节 | 原始 COFF 时间值 | 重编 COFF 时间值 |
| --- | ---: | ---: | ---: | ---: |
| qing-zip.exe | 38,665,216 | 38,674,944 | 1798657387 | 1798661513 |
| obz.exe | 11,836,928 | 11,836,928 | 1798657328 | 1798661391 |
| obz-worker.exe | 687,616 | 687,616 | 1798657318 | 1798661381 |

本次工具链仍会报告未用代码、GPUI 浮点推导和 `proc-macro-error2 2.0.1` 的未来兼容性警告。构建成功只能证明当前固定环境可用。旧版升级、锁定目的文件、更新助手及重试需要单独验收。

## 复跑

使用[构建依赖](packaging.md)和[旧版基线](baseline.md)，只对已审核过的源包执行构建脚本。下面的检查脚本位于复核提交 `7e2fe65`，不在更早冻结的产品源码包中。原始便携 ZIP、同名展开目录、源码 ZIP 和可信 `build.json` 应在同一目录。请在新的 PowerShell 会话内运行，先把已核对的 NSIS 目录和独立 7-Zip 路径赋给 `$nsisDirectory` 与 `$sevenZip`。每次都用新的输出目录。

```powershell
. .\scripts\native-env.ps1
$kit = "dist/ab-workbench-23"
$pin = "0b54ae68a535f74acdbb4a4dec5996a83778d9dabae34576e23566d28d6df24e"
$sourcePin = "a9e2918ff1b2d42db4578f4b3e82f6b493657373b12f0a68f0128c0b133129c5"
$exe = "$kit/qing-zip-0.20.0-portable/qing-zip.exe"
$lab = (New-Item -ItemType Directory -Path "evidence/review-$([guid]::NewGuid().ToString('N'))" -ErrorAction Stop).FullName
$env:TEMP = $env:TMP = $env:TMPDIR = $lab
python -B -X utf8 scripts/native-bench/ordinary_interop.py --release evidence/baseline --candidate $exe --pin $pin --seven $sevenZip --out "$lab/interop"
if ($LASTEXITCODE) { throw "interop failed" }
python -B -X utf8 scripts/native-bench/compare_cli.py --release evidence/baseline --candidate $exe --pin $pin --out "$lab/cli"
if ($LASTEXITCODE) { throw "CLI contract failed" }
python -B -X utf8 scripts/rebuild-native-source.py --source "$kit/qing-zip-0.20.0-source.zip" --source-sha256 $sourcePin --build "$kit/build.json" --pin $pin --nsis $nsisDirectory --out "$lab/rebuild"
if ($LASTEXITCODE) { throw "independent build failed" }
```

`$sevenZip` 指向独立的 `7z.exe`。其目录还须有同版 `7z.dll`。`$nsisDirectory` 指向与清单中摘要相符的 NSIS 3.11 工具目录。需要本机已准备的 Cargo 源缓存和 Windows 编译环境。常规完整打包仍需可核验的 Git 源树。

## 本机证据

下表中的相对路径均从 `evidence/` 开始。首份源码复核回执使用较早的检查脚本。第二次明确隔离三个临时目录环境变量及 Python 临时目录，新增原始便携 ZIP 比对，并把完成状态和字节一致性分开记录。

| 文件 | SHA-256 |
| --- | --- |
| `ab23-interop-01/receipt.json` | `55638e5414818cc80639593d6ff783f1c1c440720dfac527c0c2f6d00740e94c` |
| `ab23-cli-01/receipt.json` | `ea458ed00343a073327ae903edd2b68dd6c6e9f7826473e98c254e3cd25bbda6` |
| `ab23-cli-02/receipt.json` | `e0fd51955415c02253b3a59dbc68f786caf8ce769937f9dceae2606c92369de9` |
| `ab23-cli-03/receipt.json` | `90416381697ce1f977e4a50ce996cc2f186f259f7bde3e5e014155a9f344aa2e` |
| `ab23-cli-04/receipt.json` | `368cb7e287ab4ab2f586bb663d10cbae83f66e195c6e45b80e37193397a2ce90` |
| `ab23-source-01/receipt.json` | `78f1a77ce7da4e0bd4fe9ce833e681bf79bc737fc8d9e112c2a0c7f71940c2cf` |
| `ab23-source-02/receipt.json` | `e72a190c30547cbab98b46b960b4aa6dfe7f8b42213d61f7488c1788157aada0` |
| `ab23-source-02/build.log` | `ccbd427511781a9b195631e268285b95af47180bf21948e6755be60d47bfaba6` |

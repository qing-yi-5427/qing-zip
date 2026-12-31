# 0.20.0 第 25 轮的格式、命令行与源码复核

使用[本轮已核对的四份交付物](ab-workbench-25.md)。旧版为主线 `e3aa609c` 对应的 0.18.0 x64，新版为 `fd0e3a2e18ac898e88dbde84035763efb44722d2`。本文记录功能与来源，[第 23 轮的三批成绩](ab23-classic-performance.md)只说明当时程序的表现。这些检查使用本机已备好的工具与依赖，不代表空白系统可以离线构建。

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
- 与[第 23 轮](ab23-compatibility.md)最终脚本和回执逐条对比。两轮中的 `obz.exe` 及 `obz-worker.exe` 均逐字节一致。18 组请求在每端的退出码和两条输出流摘要均保持一致。

## 从交付源码另起目录编译

[独立构建检查](../../scripts/rebuild-native-source.py)把已核准的源码 ZIP 解到新目录，确认 Git 看不到父工作区，没有既有 `native/target`。从头执行 `scripts/build-native.py --build-only --offline`。项目源包含 2,836 个文件，核对 45 份组包输入、757 份编译来源、504 个依赖版本、编译参数、运行时及 NSIS v3.11。组装临时便携包，核对 PE 安全选项和导入、图标、授权文件及文件集合。通过 ZIP 和 7z 的往返、冲突和截断输入检查。没有启动安装器，也没有另行生成安装介质。

**能够编译并完成普通压缩往返，重编的 EXE 没有逐字节复现。** 66 个文件中 63 个与交付包相同。3 个 EXE 的摘要不同，主程序增大了 9,216 字节。下表列出两端 COFF 时间字段和长度。现有证据不足以解释全部差异。离线复核临时目录已自动清理，交付和升级以原始包及摘要为准。

| 文件 | 原始字节 | 重编字节 | 原始 COFF 时间值 | 重编 COFF 时间值 |
| --- | ---: | ---: | ---: | ---: |
| qing-zip.exe | 37,017,600 | 37,026,816 | 1798667027 | 1798667411 |
| obz.exe | 11,836,928 | 11,836,928 | 1798657328 | 1798667222 |
| obz-worker.exe | 687,616 | 687,616 | 1798657318 | 1798667203 |

本次工具链仍会报告未用代码、GPUI 浮点推导和 `proc-macro-error2 2.0.1` 的未来兼容性警告。构建成功只能证明当前固定环境可用。旧版升级、锁定目的文件、更新助手及重试需要单独验收。

## 复跑

使用[构建依赖](packaging.md)和[旧版基线](baseline.md)，只对已审核过的源包执行构建脚本。下列脚本已包含在本轮冻结的项目源码中。原始便携 ZIP、同名展开目录、源码 ZIP 和可信 `build.json` 应在同一目录。请在新的 PowerShell 会话内运行，先把已核对的 NSIS 目录和独立 7-Zip 路径赋给 `$nsisDirectory` 与 `$sevenZip`。每次都用新的输出目录。

```powershell
. .\scripts\native-env.ps1
$kit = "dist/ab-workbench-25"
$pin = "21629f47e67ca86902a204a088e44aa058cebe58751a570344bd286b312912f3"
$sourcePin = "d3a25235836f990a6036ecd38a03a51e51994999177ba660f93b7789d9b46051"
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

## 从第 23 轮的同号安装换到本轮

两份本地包的版本号都为 0.20.0。核对[版本判断和受管清单](../../scripts/native-deploy/src/catalog.rs)以及[安装入口](../../scripts/installer.nsi)。安装器允许在原路径与登记、旧文件摘要一致的前提下替换同版本包。构建编号和构建时间不参与排序。请避免在新版上重跑旧安装程序。需要保留当前版本时不要依赖“版本号相同”判断。旧版 0.18.0 的一键解压偏好迁移不属于此路径。

[从 0.18.0 升级](ab-workbench-25.md)与本组独立计数。两份 0.20.0 安装介质的 67 个受管文件中有 64 个相同，另 3 个为主程序、卸载器及第三方修改声明。11 项内存登记中只有 `NativePackageFiles` 变化。使用额外的测试模块，复制部署源码后在复制和移动边界插入指定错误，未更改发行代码。独立测试 1 项通过，22 项未选入，20 个状态检查均有记录。

| 故障点 | 次数 | 实测结果 |
| --- | ---: | --- |
| 暂存、备份、发布 | 各 3 次 | 逐处注入失败，核对原 67 个文件和 11 项内存登记。 |
| 写登记、写完读回 | 各 1 次 | 前者模拟唯一更改项写入失败，后者核对已写入后再恢复。 |
| 正常重试、旧卸载清单 | 重试 1 次，旧清单检查及移除各 1 次 | 新包生效。旧清单在改动文件前被拒绝。 |
| 缺件与修复 | 另加 1 次修复发布失败 | 主程序缺失时预检返回 2。失败后缺件状态不变，重试通过，再次安装没有重复改写。 |

前两行合计 11 处换包故障。4 个无关文件的内容始终未改变。这里用正常返回的 I/O 错误和内存登记模拟失败，不包括断电、强制结束、真实登记或安装器页面。升级、卸载入口和文件关联仍需独立系统验收。

## 本机证据

表内路径相对 `evidence/`。同版本复核的脚本、附加 Rust 模块、调用记录和重跑说明位于 `desktop/ab25-same-version-01`，仅适用于这两份固定交付物。随后将[可复跑版本](../../scripts/native/same-version/rehearse.py)保存在 `7877a0e`，重新执行的 20 条记录与原演练逐字节一致。[两次通过的记录及移植时的失败](upgrade-rehearsal.md)单列，复跑不重复累计覆盖。另有[独立的导出工具](../../scripts/native_source.py)，提交 `e4ba036`，用于在 Git 目录内核对源码包。复导出第 23 轮和本轮均与原 ZIP 逐字节相同。

| 文件 | SHA-256 |
| --- | --- |
| `ab25-interop-01/receipt.json` | `25aaea7648ae2a0793fbf79d53f1af84bfb39144fb9afdfff1453a9bc5524fc8` |
| `ab25-cli-01/receipt.json` | `7fdac2693122ee9e5d6b09cd5db439b23661c560f106ccde263747c1a4b41a35` |
| `ab25-source-01/receipt.json` | `1180a86dcd853c4c09050587f34defeeeb756b373d6de09067d0de00c5628bec` |
| `ab25-source-01/build.log` | `ee1cc5a983b17e33394c174f570e5e7634fbc200578d4f39d26dda051cdd469c` |
| `desktop/ab25-same-version-01/report.md` | `746989d4a69d7f22319012dac75a493c596e4db7f6d3ae5bbee4e60f9aaaaf6f` |
| `desktop/ab25-same-version-01/run-01/receipt.json` | `5bdf1dc1f3bc5a74067c5873c6b90ca0b5a38790ce93fe96f2ee7c7720271744` |
| `desktop/ab25-same-version-01/run-01/checks.tsv` | `d70ce9b3478845fe6dc98ac8c378802361de1d52cdacfb25c5dabdeb8c6280bc` |
| `desktop/ab25-same-version-01/run-01/cargo.log` | `7b1d496d1ec6afbf6ba1a1273e8444f8aac4b1ece66ddb520ea314ab3968facc` |
| `same-ab23-ab25/run-02/receipt.json` | `27fc1bdbb73a9becf2272cef22a0f9951e28983a2c893c4d74a191f182e54b84` |
| `same-ab23-ab25/run-02/checks.tsv` | `d70ce9b3478845fe6dc98ac8c378802361de1d52cdacfb25c5dabdeb8c6280bc` |

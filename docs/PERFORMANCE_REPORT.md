# 性能基线

下表保留已测安装版的参考值，供定位明显回退。Windows 11 x64 build 26300，产品提交 `be86c35`。每档预热一次，保留系统文件缓存，使用新的进程和输出目录测五次，校验输出的目录和 SHA-256。[历史测量及波动范围](https://github.com/qing-yi-5427/qing-zip/pull/70)

| 普通 ZIP 操作 | 中位数 |
| --- | ---: |
| 创建 32 MiB、4 个文件 | 126.23 MiB/s |
| 解压同一组文件 | 336.58 MiB/s |
| 解压深层目录树样本 | 1.09 秒 |

[已安装 ZIP 测量脚本](../scripts/measure-installed-zip.py)记录端到端耗时与进程树资源。比较两个版本的大型 ZIP 追加可使用[追加基准](../scripts/measure-large-zip-add.py)。

## 对比多个版本的解压耗时

使用两个隔离的 x64 Release 目录，各自放置同一次构建的 `obz.exe`、`obz-worker.exe` 和匹配的运行库。不要覆盖安装目录。用 Python 3.11 或更新版本运行[配对基准](../scripts/benchmark-extract-pairs.py)。下例中的工作目录应已存在，回执路径需为新文件。

```powershell
python scripts/benchmark-extract-pairs.py --base .\base\obz.exe --candidate .\candidate\obz.exe --sevenzip .\runtime\7zip\7z.exe --rar C:\Tools\Rar.exe --work-dir .\scratch --receipt .\paired.json
```

- 不提供 RAR 压缩工具时跳过 RAR。默认覆盖 1,501 个小文件、16 × 4 MiB 混合数据、32 × 8 MiB 混合数据和 32 MiB 单文件，另测固实 7z。加上 `--cases project.zip,project.7z,project.rar` 可单独复测提交 `997f2c5` 的代码、图片和运行库，包含可触发 BCJ 过滤的文件。加 `--smart` 测智能解压。
- 每项先预热一对，保留系统文件缓存，再交替顺序测五对。每次从启动 CLI 计时到退出，目标目录事先不存在。计时后逐文件比对路径、大小、SHA-256、目录树及源包哈希。加速比为基线中位耗时除以候选版中位耗时。脚本默认自动清理样本和输出。
- 加上 `--previous .\previous\obz.exe --rounds 6` 可同时对比中间版本。每个版本各预热一次，随后逐轮轮换起始版本。轮数取 3 的倍数，每个版本排在前、中、末位的次数相同。回执中 `speedup` 对比基线，`speedup_vs_previous` 对比中间版本。
- 诊断时另设 `OPEN_ARCHIVE_PROFILE=1` 直接运行 CLI。查看 `OA_DIRECT_LANES`、`OA_PHASE direct-batch` 和 `OA_DIRECT_EXTRACT` 确认实际解码与写出路径。配对测量关闭诊断输出。
- 用 `--include` 指定单个归档内文件，可以单独测量选取解压。计时后检查该文件和必需的父目录，出现多余文件或目录也视为失败。选取与整包写出的工作量不同，分别报告各自的加速比。

### 可选样本

将下表中的完整文件名以逗号分隔传给 `--cases`。所有格式使用同组源数据。可以先用 `--prepare-only --corpus <新目录>` 和压缩工具参数创建一份固定样本，再在测量时指定同一个 `--corpus`。这种用法会保留样本，完成测量后可清理该目录。

| 文件名 | 目的 |
| --- | --- |
| `medium.zip`、`medium.7z`、`medium.rar` | 256 个 256 KiB 的混合数据文件，观察单个文件较小时的调度开销 |
| `large-blocks.7z`、`large-deflate64.zip` | 与 `large` 相同的 32 × 8 MiB 数据，分别使用 16 个固实块和 Deflate64 |
| `large-blocks.rar`、`large-solid.rar`、`large.rar` | 同一组混合数据，分别使用 RAR5 的 `-s2`、`-s` 和 `-s-`。用 `l -slt` 核对实际分块 |
| `large-max.zip`、`planes-max.zip` | 同组的 256 MiB 混合数据和 1 GiB 模拟数值，Deflate 等级 9。生成器在两处 ZIP 文件头设置 Maximum 标志 |
| `catalog.zip`、`catalog-max.zip`、`catalog-deflate64.zip`、`catalog-bzip2.zip` | 4,096 份模拟软件包语言资源和一份 README，分布在 16,385 个隐式目录中。分别测完整解压与 `--include README.md` |
| `tree.zip`、`tree.7z`、`tree.rar` | 1,536 个模拟组件包，共 4,608 个文件、3,074 个目录，覆盖重复访问父目录的情况 |
| `numeric.zip`、`numeric.7z`、`numeric.rar` | 16 个 16 MiB 的模拟 12 位数值平面，以小端 16 位整数保存，侧重熵解码 |
| `planes.zip`、`planes.7z`、`planes.rar`、`planes-blocks.7z` | 同样的数值分布扩大到 64 个文件，共 1 GiB，同时比较非固实 7z 和 32 个固实块的 7z |

### 并行适用范围

自动线程设置下，普通无冲突的完整解压可分批写出小文件，每批最多 256 项或 2 MiB。单卷归档按独立解码单元、处理器数量、可用物理内存和提交余量选择并行度，上限为 16 路。每路重新核对归档清单，额外消耗 CPU 和内存。ZIP 中央目录超过 8 MiB 时关闭并行扩展。

7z 和符合条件的单卷 RAR5 按实际压缩块分配任务，同一块的成员始终由同一个解码器按顺序处理。RAR5 还要复核每个成员的固实依赖、压缩方法、字典大小和分组数。单块固实包、经典固实 RAR 和单个大文件不能靠增加外层解码器提速。手动指定线程、密码和冲突处理不启用这项调度。结果仅覆盖 CLI 到退出，不包含桌面窗口启动或用户确认时间。

### 核对选取解压

例如，先用 `--prepare-only --corpus .\catalog --cases catalog.zip,catalog-max.zip,catalog-deflate64.zip,catalog-bzip2.zip --sevenzip .\runtime\7zip\7z.exe` 准备样本。给上面的三版本命令加 `--corpus .\catalog --include README.md` 测选取，去掉 `--include README.md` 测整包。项目快照可选 `payload/docs/PERFORMANCE_REPORT.md`。两次各用一个新的回执路径。

对支持的明文 ZIP 和带 BCJ 过滤的 7z，选取解压仍由原解码器校验全部成员。只有选中项能获得写入句柄，未选中数据不落盘。对照回归使用故意损坏的未选中项，要求整次解压报错。沿用直接解压最近 4,096 个文件的回滚窗口，超出窗口的早期已校验文件可能保留并报告数量。

与 7-Zip 的日常对照使用同一台机器、同一份文件与压缩设置，每组测三次，记录中位数、范围和缓存条件。分别测约十万项归档打开、1 GB 混合文件解压、数万小文件创建，以及双击包内文件到预览可见。把时间和对应版本放在修复 PR 中；上表的单产品数据不能用于推断这四项的相对速度。

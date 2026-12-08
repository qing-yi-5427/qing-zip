# 性能基线

下表保留已测安装版的参考值，供定位明显回退。Windows 11 x64 build 26300，产品提交 `be86c35`。每档预热一次，保留系统文件缓存，使用新的进程和输出目录测五次，校验输出的目录和 SHA-256。[历史测量及波动范围](https://github.com/qing-yi-5427/qing-zip/pull/70)

| 普通 ZIP 操作 | 中位数 |
| --- | ---: |
| 创建 32 MiB、4 个文件 | 126.23 MiB/s |
| 解压同一组文件 | 336.58 MiB/s |
| 解压深层目录树样本 | 1.09 秒 |

[已安装 ZIP 测量脚本](../scripts/measure-installed-zip.py)记录端到端耗时与进程树资源。比较两个版本的大型 ZIP 追加可使用[追加基准](../scripts/measure-large-zip-add.py)。

## 对比两个版本的完整解压

使用两个隔离的 x64 Release 目录，各自放置同一次构建的 `obz.exe`、`obz-worker.exe` 和匹配的运行库。不要覆盖安装目录。用 Python 3.11 或更新版本运行[配对基准](../scripts/benchmark-extract-pairs.py)。下例中的工作目录应已存在，回执路径需为新文件。

```powershell
python scripts/benchmark-extract-pairs.py --base .\base\obz.exe --candidate .\candidate\obz.exe --sevenzip .\runtime\7zip\7z.exe --rar C:\Tools\Rar.exe --work-dir .\scratch --receipt .\paired.json
```

- 不提供 RAR 压缩工具时跳过 RAR。默认覆盖 1,501 个小文件、16 × 4 MiB 混合数据、32 × 8 MiB 混合数据和 32 MiB 单文件，另测固实 7z。加上 `--cases project.zip,project.7z,project.rar` 可单独复测提交 `997f2c5` 的代码、图片和运行库，包含可触发 BCJ 过滤的文件。加 `--smart` 测智能解压。
- 每项先预热一对，保留系统文件缓存，再交替顺序测五对。每次从启动 CLI 计时到退出，目标目录事先不存在。计时后逐文件比对路径、大小、SHA-256、目录树及源包哈希。加速比为基线中位耗时除以候选版中位耗时。脚本默认自动清理样本和输出。
- 诊断时另设 `OPEN_ARCHIVE_PROFILE=1` 直接运行 CLI。查看 `OA_DIRECT_LANES`、`OA_PHASE direct-batch` 和 `OA_DIRECT_EXTRACT` 确认实际解码与写出路径。配对测量关闭诊断输出。

自动线程设置下，普通无冲突的完整解压可分批写出小文件，每批最多 256 项或 2 MiB。支持独立解码的单卷归档可按资源使用最多八路解码，增加 CPU 和内存用量。单个压缩流和依赖前序数据的固实块仍由原解码器顺序处理。指定线程数、密码、选择性解压和冲突处理保留原有路径。这些对照不包含桌面窗口启动或用户确认时间。

与 7-Zip 的日常对照使用同一台机器、同一份文件与压缩设置，每组测三次，记录中位数、范围和缓存条件。分别测约十万项归档打开、1 GB 混合文件解压、数万小文件创建，以及双击包内文件到预览可见。把时间和对应版本放在修复 PR 中；上表的单产品数据不能用于推断这四项的相对速度。

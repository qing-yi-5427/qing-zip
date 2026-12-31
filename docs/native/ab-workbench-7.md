# 第七轮原生桌面回归

2026-12-29 UTC。Windows 11 26300 x64、Ryzen 7 9800X3D、RTX 5090 D、144 DPI。用 0abe48ac5ac6a8423f94f70155e66a6736da86f6 干净工作树从源码重新构建，未使用打包脚本的复用二进制选项。保留 v0.18.0 的独立 Release 作为对照。未经安装、发布或关联。

## 构建身份

| dist/ab-workbench-7 下的文件 | SHA-256 |
| --- | --- |
| build.json | 9e60a7d5ad6f18a8de5e6e7de75eeaf9b9f55289b63fa4da4ea844e882a8443b |
| qing-zip-0.19.0-dev.1-portable.zip | 658f53b000773e77add94c1a8e4cbdcb620cff946f9d930b866786dfe60b741f |
| qing-zip-0.19.0-dev.1-setup.exe | f19f24e2ea6e0448291f96f93f31a7e4959a12263dca2968b7d8adf6ac913a44 |
| qing-zip-0.19.0-dev.1-engine-sources.zip | 9b574e5ffa74ca64b3fe20c5d857e81a6fc70b154df19ab2da68c73191a3e6e5 |

独立核验 `python scripts/audit-native-build.py dist/ab-workbench-7/build.json 9e60a7d5ad6f18a8de5e6e7de75eeaf9b9f55289b63fa4da4ea844e882a8443b --icons`。程序、安装程序和卸载程序的资源组各含 12 档图标，16 到 256 物理像素与构建图源一致。核对 61 个便携版文件与 106 个引擎源文件。图标和文件检查不涉及运行安装器、创建快捷方式、覆盖升级或卸载留存数据。

## 实际操作

每项使用普通临时文件、隔离配置、私有 Win32 桌面、真实 GPUI 窗口与 Windows Job。下表 18 组共 127 项全部通过。155 次新程序主启动，另有 2 次转交、1 次旧程序启动。逐项复核计划、结果、截图清单和散列，解码全部 398 张原图检查像素。下表仅对应此构建，后续分支改动另测。

- 72 项覆盖明暗主题和窄屏、创建与添加、保存冲突、列表选择、加密、成功与中断的重试、升级、会话与恢复、校验、普通及 RAR 工具、并发与取消。已知密码来自临时样本。会话使用随测试提供的本地助手。
- 另 55 项覆盖 20 种输出格式、7z 和自解压其余 14 种方法组合、两项错误输入、压缩参数及预设。按格式回读成员或字节。自解压程序只检验存根与归档，未执行。
- 原始失败和排除项目见[第六轮记录](ab-workbench-6.md)。没有重放发生系统中断的右键场景。本机未运行 ADS 写入、事务、特殊文件系统边界、真实回收或系统关联测试。私有桌面不代表前台帧率或真实外部应用互操作。
- 下表统计测试案例，完整需求按[功能迁移清单](parity.md)单独核销。可用 `python scripts/native-bench/audit_workbench.py --pixels --index docs/native/ab-workbench-7.md` 复核本机回执。

## 证据索引

| 别名 | qing-zip.exe SHA-256 |
| --- | --- |
| ab7 | b03c0f6ba59c7479ec857feb9db5cd52ed89732d9655a0108a0e829245ae33fd |

| evidence 下目录 | 程序 | 场景 | 启动 | PNG | 汇总 JSON SHA-256 |
| --- | --- | ---: | ---: | ---: | --- |
| workbench/ab7-workbench_appearance | ab7 | 2 | 4 | 12 | 17649b7c931273faa81c7d976a7b579e52245e9bce9528d82c47ef62dae1dd5c |
| workbench/ab7-workbench_output | ab7 | 6 | 6 | 22 | 4c69a90a8d3225ef84f902749485ef885950b156ea8974f2667b467f3ab3f834 |
| workbench/ab7-workbench_sources | ab7 | 3 | 3 | 10 | 259e09dce4befb801d7ab66cf8c362db02b277ec729d1104874bdf9c8d05d54d |
| workbench/ab7-workbench_create | ab7 | 1 | 1 | 6 | 233d1bfde3c7d5de0c9f1eee10e1d91c7b58490190362a6b0e96f8dafc956671 |
| workbench/ab7-workbench_add | ab7 | 3 | 3 | 8 | 967d3bd81346c44c28577bcec904046210d44880dcea2b7a8820800210eddef4 |
| workbench/ab7-workbench_encrypted | ab7 | 12 | 27 | 50 | eec02083adb600dd96b6a5efdb0119513d11c4fdeeef59570c4dcfc5fa3e2c81 |
| workbench/ab7-workbench_upgrade | ab7 | 1 | 2 | 5 | e623c5d275622a146026eeec2d06a8099f9d1ae6f2cfd68336c15eb403e4e02a |
| workbench/ab7-workbench_retry | ab7 | 1 | 2 | 2 | 4b06669c41359e9c3bbcfabd312512d7f6cfbdfd6c8797e3a97af105b29baf1a |
| workbench/ab7-workbench_sessions | ab7 | 12 | 13 | 29 | d8c9d5ab1b9af0f786ff61f4192f84fbcf2046bad4a9f35ac78c4767d0139aee |
| workbench/ab7-workbench_menu | ab7 | 1 | 1 | 7 | b5b74abf903487a06df67e63ec477cdf1fbddf1d6a374382005d2ad30e50f193 |
| workbench/ab7-workbench_recovery | ab7 | 4 | 4 | 12 | adeb6cbcc8e4f50b59baff8e48e110f5cb20711e3c56a4a49a16f475407b71cc |
| workbench/ab7-workbench_rar | ab7 | 5 | 6 | 20 | e0d5875eb4cd201f99e3dda98cf45d011dc0f22aabd849e7c5119c4f3fbf2469 |
| workbench/ab7-workbench_digests | ab7 | 5 | 5 | 17 | 958e1737aea9d9e8958ca2a4e50df8d7f4de4d2bc733f6ce24848270f13928a1 |
| workbench/ab7-workbench_tools | ab7 | 5 | 5 | 26 | ce90d5dfb5c0f78909cec073a920e049b99873fb42e028916770d80ffb143b12 |
| workbench/ab7-workbench_parallel | ab7 | 4 | 4 | 9 | e4beedc757c9a298c814123219a6411809ae7462143f8b646af4614ed43f45e4 |
| workbench/ab7-workbench | ab7 | 7 | 8 | 19 | 22c48773e12ad85a6120b08ca7c4ae638938e1b0c81d135a5a296cf1fc13d912 |
| workbench/ab7-workbench_formats | ab7 | 36 | 36 | 84 | 7bb15ebfe8d257bc070a5c0ee0ede7af2d3248a8e8e99e1124fd3c1133867282 |
| workbench/ab7-workbench_options | ab7 | 19 | 25 | 60 | a90a2b9471b00107ae97359511a5c2b90b6fb81dbd38b3a31c03ace59974f569 |

# 第八轮 Windows x64 内部对照构建

构建于 2026-12-29，源码固定在 `e0aa4ef93270c27df10b88022261ec479cb35f49`，比较基线为 v0.18.0 的 `e3aa609c779e430669dd184e6134704f172bc8ba`。这是独立工作树的阶段性构建。主线、现有安装、系统关联和发布渠道均未改动。

## 本次范围

- 应用、安装、卸载和五种可选的文件类型图标。应用内成员图标分色在此版本之后实现。
- 明暗、高对比度、辅助窗口标题栏，Windows 集成确认界面与卸载行为，受保护输入框和工作台交互。
- `dist/ab-workbench-8` 位于工作树内，文件均为 `0.19.0-dev.1`。校验清单及截图随本机证据保留，避免把测试产物加入源码。

## 交付物校验

| 文件 | SHA-256 |
| --- | --- |
| build.json | `1eaa5b7fdc20c291bb2a749d381622870ca75f4b0123cb6fe6408221ddcf3dad` |
| qing-zip.exe（34,881,536 字节） | `cd816cf433f3a96d8a130093b962e26f723b9fe30b232c5a995de06ddbc0a013` |
| qing-zip-0.19.0-dev.1-portable.zip | `2628019d51295888175f50b94fddbd209e3d2fa947d806e76e83dc6a0dfc9574` |
| qing-zip-0.19.0-dev.1-setup.exe | `2877e5600a0658e12265278961096c4fc9904cb5d8cb82d9131d259ab8a6dd38` |
| qing-zip-0.19.0-dev.1-engine-sources.zip | `9b574e5ffa74ca64b3fe20c5d857e81a6fc70b154df19ab2da68c73191a3e6e5` |

`scripts/audit-native-build.py --icons` 逐项检查了 661 份源码、33 份打包输入、66 份便携内容、106 份引擎源码条目、504 个依赖版本、503 个 crate 文件摘要、945 份授权材料和 21 份补充记录。主程序和两个安装相关程序的 12 档图标通过比对。另查主程序，未发现 Debug 专用的高对比度和确认对话框测试入口，独立配置和测试编辑器限制仍在。

`evidence/design/ab8-explorer` 与 `evidence/design/explorer-03` 下的 `formats.png`、`light.png`、`dark.png` 逐字节一致。这覆盖 5 种文档、12 档尺寸、两组背景，共 120 个 Windows 绘制样本。未向当前用户注册图标或改变默认程序，资源管理器真实缓存和关联切换留给隔离系统。

## 实窗回归

同一便携版在私有桌面启动，每个场景使用独立配置和临时样本。回执按主程序摘要和截图摘要核对，像素检查用于发现空白、尺寸和保存异常，另作人工审图。

| 批次 | 场景通过 | 进程启动 | 截图 | 本地审计日志 |
| --- | ---: | ---: | ---: | --- |
| 主题、密码输入、窄窗、动效、外观、启动 | 19/19 | 21 | 61 | `evidence/ab8-first-aud.log` |


回归中发现三个不一致，均保留原始失败记录。

- 两个工作台的旧状态相互覆盖，见[设置持久化](upgrade.md)和 `evidence/ab8-s03-red*`。
- 目标路径为空或不完整时的操作状态见[预计位置](extraction-location.md)。`ab8-proj-control-workbench_projection` 保留旧行为。
- 普通解压强制关闭智能目录，成功的解压方式没有默认沿用。使用 `workbench_extract_preferences.py` 在该版本执行，`ab8-dest-control-workbench_extract_preferences` 两项通过，普通解压、跨标签和本次选择三项未通过。第三项在旧版没有找到新文案，只反映交互差异。完整修复需用后续版本验证。

本轮未执行系统安装、卸载、默认应用切换或真实回收。该版本保留作 A/B 观测基准，不能用于正式发布。首轮启动、搜索、排序、输出、命令行和可见窗口的独立测量详见[第八轮性能记录](ab8-performance.md)。

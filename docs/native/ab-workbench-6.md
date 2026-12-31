# 第六轮桌面验证和后续修正

2026-12-29 UTC，Windows 11 26300 x64，Ryzen 7 9800X3D、RTX 5090 D，144 DPI。每次采用独立配置和普通临时文件，Windows Job 管理进程，隔离的 Win32 桌面承载真实窗口。截图与可访问节点共同核对控件，文件按成员、内容、CRC 或格式回读。程序身份按每组实测时的散列记录，后续 Debug 修正需要在干净 Release 上复验。

## 创建归档

- C03、C04 的 36 个场景包括 20 种写出格式、7z 和自解压包的其余 14 种方法组合，以及 2 组对单流格式输入错误的拒绝。测试脚本按格式选用独立阅读器、标准库或发行物自带的引擎回读载荷。自解压包仅核验存根和归档，没有启动其中的程序。方法与格式的覆盖不代表已完成所有旧软件和第三方解包器的交叉兼容测试。
- 19 个[压缩选项与预设场景](creation-options.md)覆盖单独启动、重开后的选项和实际输出。两组 Release 测试合计 55 项，61 次启动，144 张截图。
- C01、C02 后续调试版检查 121 项来源的键盘选取、移除与撤销、同名冲突、保留上级目录、自定义名称和名称回退，回读实际包内路径及内容。另核对复合后缀、引号内完整目标、无效名称修正和相撞目标重新编号。各场景使用各自的临时目录树，核对被保留文件的摘要和修改时间。
- 480 逻辑像素宽的深色窗口中，两项同名周报以最短可分辨的父路径显示。保存位置失焦后折叠中间目录，焦点内可编辑原路径。移除、撤销、再移除后在原始长路径生成 ZIP，逐项读回 3 个保留成员，原始 4 个文件不变。
- 跨窗口复制导出的暂存目录会在退出时清理。83201e1 禁止自动建议和手工选择此类目录作为保存位置。[桌面投递](desktop-integration.md)另行核对重复粘贴、改选位置和退出后重新打开结果。隔离剪贴板和进程内 OLE 接收不覆盖真实系统剪贴板及 Explorer。

## 未通过或排除

- ab6 的并行任务组有两项在定位取消按钮时发现坐标偏移。1e82eaa 固定任务标题区域及进度条的占位后，四项均在调试构建复测，原先的坐标断言保留。原始失败记录不计入通过索引。
- 发生系统中断，回到工作树后发现 sources-04 和 ab6-workbench_windows 的两个汇总及部分截图无效。相关目录排除在通过索引之外，既有失败原样保留。主机出现 0x162 的 Windows 错误报告，分桶指向 WofPreDirectoryControlCallback。仅凭事件记录不能判断因果，未提权读取转储、修改驱动或重放中断场景。主机不运行备用数据流写入、事务和特殊文件系统边界测试。
- 6e62521 为新实窗套件记录独立运行计划、逐场景回执和最后的总表，写入后分别刷新到磁盘。核查程序会拒绝缺项、散列和截图不符、新旧结果混杂及未完成的计划。已完成的旧格式证据按原有索引复核。
- [同机交互与录像](ab6-interaction.md)单列真实启动、首次可见、响应延迟和端点图。显示器活动信号为 159.975 Hz，私有桌面的遮挡状态不能用于实际显示帧率结论。

## 证据索引

ab6 来自干净提交 bd54fa56a61f157d09814f3eaac936e631f0ad46，dist/ab-workbench-6/build.json 的 SHA-256 为 1f8762cde87b33fe51102cc218b1f4d21e7bb0cdeb95224ee6f9302109d4026c。其余版本是调试构建。表中存在不同版本重复检查的场景，不合计为功能覆盖率。

| 别名 | qing-zip.exe SHA-256 |
| --- | --- |
| ab6 | 610668e4c7ea4a47c8047c7d0a404359dc5e155d5aa2703c023bdf8d54e3568b |
| 任务修正版 | 0bd79aad9c77a31e4931eef1d60c7eefe96cc6f505c1dcb6f77aa5f68868d2e0 |
| 保存修正版 | 5e0b5a838880fa258074ef47c00d584c8b2aca3d6e113002611f9cd1af789116 |
| 窄窗版 | 21561f22a014d60f4be426edf27d77f013f7e4c1f7dd99f973fd117b1c2d3b8e |
| 路径版 | e8fb7a3b6f834bd7b28ce5bf48c15c8d5cda89c28d9e0e0d3dcdb82f294e9b59 |

| evidence 下目录 | 程序 | 场景 | 启动 | PNG | 汇总 JSON SHA-256 |
| --- | --- | ---: | ---: | ---: | --- |
| workbench/ab6-workbench_formats | ab6 | 36 | 36 | 84 | f9027ec458713695555f5f450e529c658a924a83d9c085e8648c721ed0d879d0 |
| workbench/options-ab6 | ab6 | 19 | 25 | 60 | edd5fb99e33a00a9c8098196be389c87e568b824b4988d2267ea3314038384bd |
| workbench/sources-03-workbench_parallel | 任务修正版 | 4 | 4 | 9 | ab946e7fcb40f391f9a825aea8b238b74b0f91182d9e0d4ad7b91b877f568f7c |
| workbench/sources-isolated-05-workbench_sources | 任务修正版 | 1 | 1 | 3 | 8f9cafac8fc09a1928c30d6e68a1e75f2e248b0aeb2482d3676cf5da76f88e66 |
| workbench/save-01-workbench_sources | 保存修正版 | 3 | 3 | 10 | ad2cbd78d9d45aa22c48c718123b04b43c5c5fcae093e3b7bd88cf791e4db00f |
| workbench/save-01-workbench_output | 保存修正版 | 4 | 4 | 12 | e68a6c8a1e96503d9b2eb438b13f4c3b5991eba31975b6477bba625813ad8f13 |
| workbench/compact-01-workbench_sources | 窄窗版 | 3 | 3 | 10 | bcc418c74894e9a425c193760ea96d1eeb6617ba50db2938f52fb4fc51b1746a |
| workbench/compact-01-workbench_output | 窄窗版 | 4 | 4 | 12 | 5bc9c5e1cc392acb41d33e76b094bc9025ce12d01862815a3785a2c67fb4f643 |
| workbench/path-02-workbench_output | 路径版 | 5 | 5 | 18 | 3d4ac7fa237ce816ad4ccd082a55dd759edd71587430fad4850122a5b1e8bf38 |
| workbench/path-02-workbench_sources | 路径版 | 3 | 3 | 10 | 00e26b77b777f27642f1db85b5d390a1ceb8cc69733843a50713b24ad3cb8f7c |

用 `python -B -X utf8 scripts/native-bench/audit_workbench.py --pixels --index docs/native/ab-workbench-6.md` 检查本地回执与图像的对应关系。测试源码保留在 scripts/native-bench，原始图像、日志和 JSON 随本机证据保存，不提交到源码库。

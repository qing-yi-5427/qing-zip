# 参与 qing-zip

报告问题时，请附上“关于 qing-zip”中的版本、Windows 版本与架构、安装版或便携版、最短操作步骤及预期结果。请使用可公开分享的测试文件。[问题列表](https://github.com/qing-yi-5427/qing-zip/issues) · [私密报告](SECURITY.md)

## Windows x64 原生版

在与目标版本相同的完整源码目录构建。需要 Windows x64、Rust MSVC 工具链、Visual Studio C++ 构建工具、Windows SDK 与 `fxc.exe`、Git、Python 3.11 或更新版本。构建安装器还需要经核对的完整 NSIS 分发目录。入口见[构建说明](docs/native/packaging.md)。

~~~powershell
. .\scripts\native-env.ps1
python -B -X utf8 scripts/build-native.py --plan
cargo check --locked --manifest-path native/Cargo.toml
python -B -X utf8 scripts/test-native.py --lib --bin qing-zip
python -B -X utf8 scripts/test-native-provenance.py
python -B -X utf8 scripts/test-audit-native-build.py
~~~

`native` 是 GPUI 应用，`native-model` 管理列表模型，`qzip-gui` 提供桌面服务，`qzip-rs` 包含归档核心和命令行程序。上面的测试只涵盖其中一部分。普通 Cargo 构建可用于调试。交付需要 `scripts/build-native.py` 完成平台补丁准备、受控构建、来源和许可核对、打包和离线审核。版本变化时同步更新四份 Cargo 清单与相应锁文件，安装器内部助手另行管理。

## 回归与提交

- 先查阅[验收清单](docs/native/parity.md)和[同机测试记录](docs/native/README.md)。在 PR 中写明可见变化、验证步骤和实际结果。归档修改、取消、解压与覆盖请记录原包及输出状态。
- 用独立临时目录和合成数据测试。不要在主要工作环境上执行整套引擎和系统集成脚本。真实安装与卸载、系统关联、备用数据流写入、事务及特殊文件系统边界需要获准的可丢弃环境。
- 每轮截图、原始回执和打包产物放在 PR 或 CI 附件。长期展示用的真实界面截图放在 `assets/screenshots/`，小型固定测试样本放在 `scripts/fixtures/`。检查 `git ls-files --cached --ignored --exclude-from=.gitignore` 和 `python scripts/check-tracked-artifacts.py origin/main` 的结果。
- 使用 `cargo audit` 复核变更涉及的锁文件。引入或更新第三方文件时同步更新对应许可、来源、运行时记录与构建核验。核对便携版、安装包、引擎源码及各份摘要。原创代码依 [MIT 许可](LICENSE) 提供。[第三方声明](licenses/THIRD-PARTY-NOTICES.txt)

对照旧版时，请在独立目录检出 [v0.18.0](https://github.com/qing-yi-5427/qing-zip/tree/v0.18.0)，使用该版本的[贡献说明](https://github.com/qing-yi-5427/qing-zip/blob/v0.18.0/CONTRIBUTING.md)、[测试矩阵](https://github.com/qing-yi-5427/qing-zip/blob/v0.18.0/docs/TEST_MATRIX.md)与[性能报告](https://github.com/qing-yi-5427/qing-zip/blob/v0.18.0/docs/PERFORMANCE_REPORT.md)。旧版网页界面和专用 Node 测试在该标签中一同保留。原生版的迁移清单检查直接读取该提交，需在本地保留相应 Git 历史。

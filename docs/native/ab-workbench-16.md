# 0.20.0 第十六轮实窗和换版复核

2026-12-30 17:37:08 至 17:38:33 UTC+8，在 Windows x64 从干净提交 `f9039b3b89429728282f6503b5103c90df0e2677` 离线构建。源码分支 `rewrite/gpui-native`。下列文件和展开的便携目录均在本机 `dist/ab-workbench-16`。版本资源核至文件版本与产品版本。此组未签名，未发布。

| 文件 | 字节 | SHA-256 |
| --- | ---: | --- |
| qing-zip-0.20.0-portable.zip | 29,167,639 | `7f5c70d9c487681031a7669f54c804881afe7f8f34209113054612df429f9a71` |
| qing-zip-0.20.0-setup.exe | 18,463,458 | `122e9b7c464039af2e3d39757a233cf9dbd5f577d942692227db151b7fcb26ab` |
| qing-zip-0.20.0-engine-sources.zip | 20,667,204 | `9b574e5ffa74ca64b3fe20c5d857e81a6fc70b154df19ab2da68c73191a3e6e5` |
| qing-zip-0.20.0-source.zip | 30,260,993 | `aae4b45665527d543b4a4362c991bcfa75c9f05bce4a3edef3d3c46bd33aa076` |

构建清单 SHA-256 为 `61b635f410180ac03fe59a48a862fd0b73d519af10d0da03d91beae271f032e1`。主程序为 `31fd4cea4516c83b10454b447497f546242ba30d4429c10859b0ce28e28091f8`，编译回执为 `4aa23926bcb89663d93b03eebb645c81ab68d1f93bb4757a0d554781a3a2ca45`。检查 745 个源码输入、42 个组包输入、66 个便携文件和 106 个引擎来源文件。主程序、安装和卸载资源中从 16 到 256 像素共 12 个尺寸相符。另核对独立项目源码压缩包内 2,741 份文件共 64,488,596 字节、对应 Git 对象和 ZIP 注释。打包、依赖及来源相关测试共 42 项通过。

## 实窗回归

17:38:39 至 18:18:23 UTC+8，在隔离桌面和专用进程组中逐一检查配置、界面和适用的文件结果。窗口报告 144 DPI、160 Hz。共有 52 组检测到合成等待放慢并启用延时，最长间隔下限为 358 ms。此处只验功能，未据此估算物理帧时间。复跑时采用上述提交中的[测试计划和同版本驱动](release-matrix.md)。

| 核对项 | 结果或 SHA-256 |
| --- | --- |
| 首次完整运行 | 132 组，525/525，未使用复跑 |
| 启动 | 631 次主程序、10 次后续实例、1 次旧版 |
| 索引 | 2,474 处链接，2,081 个不同目标，1,945 张不同截图 |
| LF 归一化计划 | `8ec86427e94f68ea6d5f7c28c2055d0aba4334f63e5c8ae5ca321f164ab5eae7` |
| `evidence/ab16-matrix01/summary.json` | `8759ba21205dbf1d7b8f54d98e27e13ccd92269218279dd90afc1efe3db1114d` |
| `evidence/ab16-index01/ledger.json` | `2e08074faeb5aeeb74a6942887b4f9a1721c79d917247c905fc54de6245e70ec` |
| `evidence/ab16-index01/index.md` | `ea4114c86df4386b7bf141b7f4ed98dc7a734cc14ff5a694c31627309e97aa98` |

## 升级媒介

将旧版 0.18.0 与本轮 x64 安装包作为数据读取。按照 [S07 普通文件演练](upgrade-rehearsal.md)复核受管内容和回退。模拟测试程序为 `184ca46aa90db6df2008d37e4496ea953b876edec5b088f4348c82d0a1160d09`，单次执行 `tests::simulation::release_plan::pinned_release`，36.17 秒通过。原有 62 份受管文件中，35 份原样保留，23 份替换，4 份退役。新增 9 份，升级后逐一核对 67 份。无归属的旧目录拒绝覆盖，另保留三份非受管样本。测试模拟登记失败、升级、修复、移除与重装。在内存中核对 61 个升级断点及安装和移除各 78 个断点，共 217 个。没有对磁盘注入故障。

回执在本机 `evidence/desktop/ab16-release-01`。未启动安装器，未更改实际安装、快捷方式、Explorer 或系统登记。真实升级、权限及文件占用仍缺隔离环境验证。额外比对早一轮清单时，起初误选了当轮文件。摘要检查拒绝该输入，改用 AB15 的清单后核对通过。此项独立于升级演练。

| 文件 | SHA-256 |
| --- | --- |
| review.md | `e6cfdf2db32678f85d84f30f46c0145ca5bc1a2032c7d9b2d2af7d6ffdc22bf9` |
| cross-check.json | `5dc1585aadbaff065e0a8d5b74c7db974a10f69f3ada96e7f53045e6d6f029fa` |
| upgrade/receipt.json | `563f9f17515d17e080d32b0398584d9642d5fce401aba79ca719a4522ddf8a58` |

## 普通范围验收

在 `evidence/ab16-matrix01` 下按下表脚本名和用例名定位。每项由同一份便携版配合临时配置执行。保留输入与结果的摘要、画面和逐步操作。实际双击关联、真实编辑器、系统剪贴板以及断电恢复不在本表。

| 项目 | 操作与核对 |
| --- | --- |
| I04 | `workbench_handoff/review` 使用各自发送目录的相对名，双份投递去重。弹窗保留焦点，结束后继续。另有 `workbench_open_queue` 的四种先后选择、`workbench_sessions/forward_during_exit` 退出时收件、`workbench_intake_limits/limits` 普通启动 1,024 项与整批超限拒绝、`workbench_intake/limits` 快捷参数上限。实际注册后的入口归入 S 组。 |
| I05 | `workbench_startup` 中未开启诊断时不写计时文件。单个 ZIP、两个 ZIP 中首个、恰在 7z 限制处各复用一次。超过 7z 限制直接走常规打开路径。另有普通预读单元证据 `evidence/desktop/logs/startup-1518.log`，涉及 32 MiB、128,000 项、同一份清单只发出一次、换包与关闭竞争。慢网络盘未实测。 |
| B06 | `browser` 的 tabs、tree、encoding、tabstrip，`browser_scale/tree` 的十万目录，和 `workbench_tab_views`、`workbench_column_tabs` 检查标签循环、树和列表的滚动与焦点、图标大小、列、排序和搜索。再核对关闭选中标签、关闭其余或全部、重开时再次要求已知密码。后两项由 `workbench_sessions` 和 `workbench_reopen_password` 覆盖。未据此断言所有缓存都在同一时刻释放。 |
| B07 | `workbench_refresh_retry` 在独立样本切走后重读失败，原目录仍有效时保留，失效后回根，清除旧选择。分别在详情与关闭后重试。`workbench_changes/replaced` 和属性换包场景拒绝沿用旧版本。无版本仅浏览的门槛见 `native/src/app/navigation/tab.rs`，此种列表没有独立实窗样本。 |
| N02 | `workbench_sessions` 的 close_all、close_others、save_exit、conflict 以三层 ZIP 核对保存、返回、丢弃及父链部分冲突。已写入内层时，中层仍待处理，外层后到的内容不被覆盖。`workbench_writeback_scope/family` 复核相关修改，`workbench_save_as/chain` 核对另存字节与原件未变。 |
| N03 | 只运行受控编辑器。`workbench_sessions/external`、two_editors，`workbench_editor_writeback` 的 direct、conflict、known 处理启动、转交、启动器退出、冲突、另存、继续编辑和结束。`workbench_writeback_scope/editor` 复核涉及祖先。另查外部程序偏好，不启动真实记事本。 |
| N04 | `workbench_sessions/external` 检查结束后再编辑不回写，重启检索。`workbench_save_as/external` 检查活动期间与重启后的过期副本、路径冲突和改名另存。`workbench_retained_versions/versions` 保留三份同秒同大小版本，核对新旧排序与旧索引。未验证异常断电。 |

### 新增和后续发现

本轮相对前一份完整计划增加 25 项。包括输入菜单、列和标签焦点、列表更新、嵌套与外部写回、旧编码注释、预览解压及创建保护。多数项具备多步检查，部分有不同起点的独立实例。前一轮的[原始计划及覆盖范围](ab-workbench-15.md)仍单列。

下列结果只说明修改后的程序，不能算入本包。各组使用同一工作主机的普通文件和私有窗口。

- `v20-probes-69` 首轮有两类断言与窗口不符。技术信息是保持原名的开关，打开第二卷时直接点明缺少的第一卷文件名。分别在 `v20-multi-70` 中按系统错误码的出现和收起、`v20-volume-70` 中按准确卷名重跑。恢复后均执行后续操作。另九组直接通过，含逐级菜单、后台暂停、调高包数、注释上限、混合 ZIPX 与条件更新。
- `8d7dd91` 修正一次送入多份独立压缩请求时关闭窗口会丢失等待项的问题。第一次测试发现回执只把状态放在行名里，长路径看不到目标文件名。第二次发现一行结果的窗口高度低于最小尺寸，后续会误判为用户调过大小。修正后 `v20-folder-70d` 四例、17 张图通过，核对两份实包、跳过、明确放弃和压缩 96 MiB 首项时取消再继续第二份。菜单选中多个文件合成一份的行为保留。早期调试图像核对见 `v20-groups-70-aud.log`，最后四例见 `v20-folder-70d-aud.log`。
- 仍缺旧版创建结果的“复制文件”动作。S05 真实 Explorer、S07 系统安装与回退、物理 IME、交互式高刷新率、特殊文件系统边界均未在此组核验。

后续 550 项、140 组的驱动和精确清单见[复跑说明](release-matrix.md)。启动诊断程序与交付二进制分别封存。

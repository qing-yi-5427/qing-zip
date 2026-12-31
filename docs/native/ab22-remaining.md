# 剩余验收项目与复查入口

[82 项迁移清单](parity.md)是验收依据。下表按第 22 轮的范围，把 40 条部分通过的项目与代表用例、仍需核对的场景放在一起。中栏链接可查测试做了什么。具体通过数、首次失败和复测见[发布包回归](ab-workbench-22.md)。普通文件、隔离配置及离线演练覆盖不到的行为单独列出。

用例可在本机实窗索引或回执里按脚本名和场景名检索。标有 † 的链接只覆盖一个相邻步骤，例如提交添加表单与实际拖入来源分别验收。一次测试只支持脚本明确断言的行为。

| 编号及入口 | 有关检查 | 未覆盖或仍有限制 |
| --- | --- | --- |
| I01　无参数启动、文件页、从路径打开 | [`workbench/browse`](../../scripts/native-bench/workbench.py) | 系统文件选择器的多选、取消、受限路径和特殊位置。 |
| I02　首页选择、拖入混合来源 | [`intake/mixed`](../../scripts/native-bench/workbench_intake.py)、[`intake/limits`](../../scripts/native-bench/workbench_intake.py)、[`intake/rev_groups`](../../scripts/native-bench/workbench_intake.py) | Explorer 拖入多种来源、拖入顺序及真实拖放取消。 |
| I03　已有归档或弹窗上的拖放 | [`sources/multiple`](../../scripts/native-bench/workbench_sources.py)†、[`add/sync_review`](../../scripts/native-bench/workbench_add.py)† | 不同窗口和弹窗的实际 OLE 命中、失焦与 Esc 退出拖放。 |
| I06　最近记录 | [`intake_limits/recent`](../../scripts/native-bench/workbench_intake_limits.py)、[`recent_changed/changed`](../../scripts/native-bench/workbench_recent_changed.py)、[`recent_focus/same_name`](../../scripts/native-bench/workbench_recent_focus.py) | 失效位置和回收成功后重启。隔离拒绝无法证明回收成功路径。 |
| I07　打开失败及分卷 | [`volume_resupply/open_gap`](../../scripts/native-bench/workbench_volume_resupply.py)、[`volume_resupply/supply_7z`](../../scripts/native-bench/workbench_volume_resupply.py)、[`repair_offer/crc`](../../scripts/native-bench/workbench_repair_offer.py) | 实际读取权限拒绝和目录规模边界，全部提示及入口需结合来源验证。 |
| B05　鼠标、键盘和右键选择 | [`browser/selection`](../../scripts/native-bench/browser.py)、[`selection_burst/header`](../../scripts/native-bench/workbench_selection_burst.py)、[`large_list/selection`](../../scripts/native-bench/workbench_large_list.py) | 实际 Ctrl 与 Shift 组合、拖选、跨屏定位以及虚拟行卸载后的区间边界。 |
| B10　复制、拖出、另存及定位 | [`archive_paths/nested_paths`](../../scripts/native-bench/workbench_archive_paths.py)、[`copy_outputs/split`](../../scripts/native-bench/workbench_copy_outputs.py)† | 资源管理器粘贴文件、从列表拖出、取消传输清理和定位到外部位置。 |
| C01　新建、粘贴、添加目录、右键压缩 | [`sources/multiple`](../../scripts/native-bench/workbench_sources.py)、[`aliases/review`](../../scripts/native-bench/workbench_aliases.py)、[`folder_queue/resume`](../../scripts/native-bench/workbench_folder_queue.py) | 系统剪贴板与混合投递，新建与外壳入口的组合。 |
| C02　名称、保存位置、单独压缩 | [`output/late_claim`](../../scripts/native-bench/workbench_output.py)、[`output_inside/inside`](../../scripts/native-bench/workbench_output_inside.py)、[`create/remaining_one`](../../scripts/native-bench/workbench_create.py) | 系统另存窗口、拖到目标目录及多包、多卷的系统交互。 |
| C07　时间信息与来源访问时间 | [`time_storage/zip_all`](../../scripts/native-bench/workbench_time_storage.py)、[`time_storage/7z_none`](../../scripts/native-bench/workbench_time_storage.py)、[`options/timestamps`](../../scripts/native-bench/workbench_options.py) | 不同来源访问时间、保留失败和特殊卷行为。归档内时间与来源元数据须分别核对。 |
| C09　创建后检查和多输出 | [`many_results/created`](../../scripts/native-bench/workbench_many_results.py)、[`created/zip_split`](../../scripts/native-bench/workbench_created.py)、[`copy_outputs/rewritten`](../../scripts/native-bench/workbench_copy_outputs.py) | 真实接收方粘贴、打开输出位置与系统级中断前后逐项核对。 |
| E02　目标和完成选项 | [`location/location`](../../scripts/native-bench/workbench_location.py)、[`extract_folders/navigate`](../../scripts/native-bench/workbench_extract_folders.py)、[`extract_preferences/skipped`](../../scripts/native-bench/workbench_extract_preferences.py) | 系统选择器、实际用户目录和完成后外部打开行为。 |
| E06　完整性检查与自动回收 | [`recycle/automatic`](../../scripts/native-bench/workbench_recycle.py)、[`recycle_review/replace`](../../scripts/native-bench/workbench_recycle_review.py) | 成功移入回收站、还原及失败反馈。此处仅覆盖被隔离拦截的路径和保护分支。 |
| E07　手动回收 | [`recycle/manual`](../../scripts/native-bench/workbench_recycle.py)、[`recycle/inner`](../../scripts/native-bench/workbench_recycle.py) | 手动回收后的实际回收站、还原、标签与最近列表同步。 |
| D01　单包及批量深度解压 | [`deep_scope/all`](../../scripts/native-bench/workbench_deep_scope.py)、[`deep_identity/extensionless`](../../scripts/native-bench/workbench_deep_identity.py)、[`batch_deep/containers`](../../scripts/native-bench/workbench_batch_deep.py) | 外部来源投递、深层多包的完整组合与真实回收。 |
| D02　限制与恢复位置 | [`deep_root_limit/root_limit`](../../scripts/native-bench/workbench_deep_root_limit.py)、[`batch_deep/limited`](../../scripts/native-bench/workbench_batch_deep.py)、[`batch_deep/reserve`](../../scripts/native-bench/workbench_batch_deep.py) | 真实磁盘耗尽、写入权限受限及异常恢复。配置限额不能模拟物理设备故障。 |
| D03　待处理节点、重新保存、结束会话 | [`deep_session/limits`](../../scripts/native-bench/workbench_deep_session.py)、[`deep_identity/same_leaf`](../../scripts/native-bench/workbench_deep_identity.py)、[`deep_records/records`](../../scripts/native-bench/workbench_deep_records.py) | 逐层失败、重试或结束后的状态与部分写出。应核对跳过根包与历史回执的措辞。 |
| D06　恢复目录管理 | [`deep_records/records`](../../scripts/native-bench/workbench_deep_records.py)†、[`deep_exit/main_exit`](../../scripts/native-bench/workbench_deep_exit.py)† | 活动记录清理保护和实际系统回收的完整生命周期。 |
| J01　后台任务与历史 | [`extract_checks/task_focus`](../../scripts/native-bench/workbench_extract_checks.py)、[`deep_attention/search`](../../scripts/native-bench/workbench_deep_attention.py)、[`parallel/overlap`](../../scripts/native-bench/workbench_parallel.py)† | 真实系统粘贴、任务定位及多窗口下进度、焦点与回收协作。 |
| M01　添加、粘贴或拖入现有归档 | [`add/failed_retry`](../../scripts/native-bench/workbench_add.py)、[`add_encryption/sync`](../../scripts/native-bench/workbench_add_encryption.py)、[`shared_add/direct_toggle`](../../scripts/native-bench/workbench_shared_add.py) | 实际拖入粘贴、来源访问时间保留失败及跨设备来源。 |
| M04　中断写回与另存为 | [`save_as/replaced`](../../scripts/native-bench/workbench_save_as.py)、[`save_as/directory_claim`](../../scripts/native-bench/workbench_save_as.py)、[`save_as/external`](../../scripts/native-bench/workbench_save_as.py) | 进程强制终止、系统级提交故障后的版本辨别和候选恢复。 |
| M06　RAR 恢复与补卷 | [`rar/rr`](../../scripts/native-bench/workbench_rar.py)、[`rar/split_volumes`](../../scripts/native-bench/workbench_rar.py)、[`rar/recover_repack`](../../scripts/native-bench/workbench_rar.py) | 真实缺卷组合、含密码的 RAR 恢复及打开恢复目录。 |
| P02　图片、缩略图、原图 | [`preview/images`](../../scripts/native-bench/preview.py)、[`preview_album/large`](../../scripts/native-bench/preview_album.py)、[`preview_extract/image`](../../scripts/native-bench/workbench_preview_extract.py) | 外部查看器、来源标记、后台驻留及完整的内存释放时序。 |
| P04　密码本及已知密码输入 | [`vault/manage`](../../scripts/native-bench/workbench_vault.py)、[`vault/remember`](../../scripts/native-bench/workbench_vault.py)、[`vault/choose`](../../scripts/native-bench/workbench_vault.py) | 仅支持手输或显式选择已知密码。旧自动尝试设置不沿用，真实账户之间的恢复未测。 |
| P05　密码错误与重试 | [`reopen_password/inner`](../../scripts/native-bench/workbench_reopen_password.py)、[`preview_password/navigation`](../../scripts/native-bench/workbench_preview_password.py)、[`preview_integrity/vault_refill`](../../scripts/native-bench/preview_integrity.py) | 多层错误、关闭标签后的状态、日志及各持久化边界。只用虚构的已知密码。 |
| T06　帮助、关于和手动更新 | [`tool_return/isolated_help`](../../scripts/native-bench/workbench_tool_return.py) | 手动联网、本地较新、离线、限流及浏览器失败等完整窗口交互。该场景主动禁网。 |
| S01　外观与窗口状态 | [`appearance/dark`](../../scripts/native-bench/workbench_appearance.py)、[`theme_windows/multiwindow`](../../scripts/native-bench/workbench_theme_windows.py)、[`motion/reduced`](../../scripts/native-bench/workbench_motion.py) | 跨物理屏幕的缩放、材质、拖动贴靠与真实系统高对比度切换。 |
| S02　主菜单、行菜单和焦点 | [`focus/automation`](../../scripts/native-bench/workbench_focus.py)、[`menu_back/view_left`](../../scripts/native-bench/workbench_menu_back.py)、[`menu_pointer/view_mouse`](../../scripts/native-bench/workbench_menu_pointer.py) | 读屏软件真实朗读、组合键、指针边缘轨迹和菜单越界。 |
| S03　旧配置导入、保存和隐私 | [`upgrade/migration`](../../scripts/native-bench/workbench_upgrade.py)、[`profile_failure/future`](../../scripts/native-bench/workbench_profile_failure.py)、[`settings_race/shared`](../../scripts/native-bench/workbench_settings_race.py) | 更多历史配置组合、实际升级的二次启动和多进程保存。工作主机不读取个人设置。 |
| S04　文件关联设置 | [`focus_windows/system_tabs`](../../scripts/native-bench/workbench_focus_windows.py)† | 真实默认应用、文件关联登记、冲突回退及按实例注销。 |
| S05　文件、目录、混选压缩菜单 | [`folder_queue/skip`](../../scripts/native-bench/workbench_folder_queue.py)、[`folder_queue/resume`](../../scripts/native-bench/workbench_folder_queue.py) | 多选菜单注册、Explorer 真实转发、顺序与实例初始化竞争。 |
| S06　右键快速解压与队列 | [`compact/quick`](../../scripts/native-bench/workbench_compact.py)、[`intake/quick_default`](../../scripts/native-bench/workbench_intake.py)、[`intake/queue_pause`](../../scripts/native-bench/workbench_intake.py) | 真实右键菜单调用、来自 Explorer 的并发请求及回收确认。 |
| S07　安装、升级、卸载 | [升级演练](ab-workbench-22.md) | 在获准的隔离 Windows 中实际安装、原位升级、回退、移除和复装。 |
| L01　双栏本地目录和归档目录 | [`local_creation/address`](../../scripts/native-bench/workbench_local_creation.py)、[`focus_windows/panes`](../../scripts/native-bench/workbench_focus_windows.py)† | 远程位置、大目录连续切换、跨页锚点与后台重新激活。 |
| L02　新建和双栏传送 | [`local_creation/create`](../../scripts/native-bench/workbench_local_creation.py)、[`shared_add/review_cancel`](../../scripts/native-bench/workbench_shared_add.py) | 本地、归档双向与移动传送、完整竞争和元数据边界须另测。 |
| Q01　已支持格式与 CLI | [`runtime_status/fallback`](../../scripts/native-bench/workbench_runtime_status.py)、[`formats/7z`](../../scripts/native-bench/workbench_formats.py)†、[`formats/zipx`](../../scripts/native-bench/workbench_formats.py)† | 其余特殊容器、磁盘映像、旧格式、输入输出和命令行错误码矩阵。 |
| Q02　文件安全、完整性和失败恢复 | [`recovery/reject_broken`](../../scripts/native-bench/workbench_recovery.py)†、[`save_as/directory_claim`](../../scripts/native-bench/workbench_save_as.py)†、[`preview_integrity/descriptor`](../../scripts/native-bench/preview_integrity.py)† | 原件恢复边界、真实系统中断、特殊文件系统和并发条件。 |
| Q03　实机性能 | [启动与资源](ab22-classic-performance.md) | 系统冷缓存、可见窗口的帧呈现、真实输入延迟和长时资源趋势。 |
| Q04　视觉与交互 | [交互与画面](ab22-interaction.md) | 前台实机、系统中文输入法、跨屏缩放、辅助软件及高刷新率。 |
| Q05　包、源码与许可 | [包与源码](ab-workbench-22.md) | 在干净系统从公开依赖重建并离线运行，验证真实安装、版本切换与移除。 |

为缩短表格，链接标题省略文件名前缀 `workbench_`。完整名称可从链接目标取得。

下列三项未计入上表。L03、L04 需要获准的可丢弃 Windows 环境，未在工作主机做链接、备用数据流写入、事务或特殊文件系统边界实测。P06 的密码猜测入口不提供。密码本仅用于手动选择或输入已知密码。

已通过项目各自的构建号、范围和报告在[迁移清单](parity.md)中逐项列出。未执行的环境测试不会因另一项通过而核销。

# Windows 桌面服务迁移

基线为 e3aa609c779e430669dd184e6134704f172bc8ba。下表逐一对应原 src/app.rs 注册的 97 项命令。表中写明服务归属，界面接入和运行验收需单独核实。历史前端与专用测试可在 v0.18.0 标签检出，Rust 库不会加载前端资源。

## 线程和生命周期

- 启动时先处理 early_action()，安装维护和 Explorer COM 请求直接结束。右键快捷任务独立于工作台。保留原包的快捷解压可以转交给同类紧凑窗口串行处理，涉及回收的请求保持独立。普通工作台调用 instance::claim_or_forward(wake)，若返回 Ok(None) 说明已转交，直接退出。
- 首实例持有 Primary 至退出，把同次取得的 InitialOpen 交给后台的 instance::queue_startup(Some(initial))。监听器可以先接收后续投递，后台分派等首批路径入队后才继续。取消首发任务时丢弃 InitialOpen 即可释放等待。首屏及后续唤醒时均需提取待办队列。
- 所有可能访问磁盘、网络、解码器或系统对话框的同步服务都应在后台运行。OLE 拖出和变更窗口外观依赖窗口线程。传入的 HWND 应属于当前进程且仍然存活。
- start_operation 返回任务 ID。使用 jobs::wait_operation(id, Some(true)) 等待进度，列表完成后用 jobs::take_archive_listing 直接取得条目和修订凭据，再 jobs::forget_operation。取消后也要等待终态，检查部分输出和回收结果。
- 批量解压在第一项启动前持久化计划，每项进入引擎前记入日志。只在日志封存或显式放弃后释放批量运行标志。关闭主窗口先调用 try_close()，失败时保留窗口，提示检查任务、嵌套和外部编辑。确认取消任务后调用 cancel_and_close()，只有返回 Ok(true) 才退出。
- 密码输入和选取已知密码使用互斥的 options.password 与 password_id。保存需要用户明确同意并通过原有解压凭据核验。拒绝自动遍历密码本和密码猜测请求。普通文件恢复、ZIP 修复和 RAR 恢复不受影响。
- 配置兼容沿用引擎与桌面的 LOCALAPPDATA 子目录、DPAPI 和记录格式。自动化进程在启动前重定向 LOCALAPPDATA、APPDATA、TEMP 和 TMP。这些变量不会隔离注册表或文件关联。开发主机不得运行修改系统集成、备用数据流、事务和特殊文件系统边界的用例。

## 本地回归

从项目根目录运行 `pwsh -NoProfile -File qzip-gui/tests/native-safe.ps1`。脚本只执行经过核对的精确用例名，构建配套工作进程，将配置、临时目录和测试样本限制在本次创建的目录中。结果保存在 `qzip-gui/target/native-safe.log`。完整测试还包括仅适合获准可丢弃环境的用例，不要在工作主机直接运行整个测试集。

2026-12-29 的首轮 x64 调试构建中，选中的 99 项全部通过。覆盖原生目录转移与修订凭据、真实 ZIP 创建与普通和选中解压、分卷校验复用、取消、嵌套保存冲突、外部编辑进程、RAR 深度解压回收交接模拟、预览、批次日志、启动预读和临时 COM 类的跨进程传参。COM 覆盖文件与文件夹两种顺序，以及选择成员消失后的整组拒绝。未写正式系统关联，未调用系统回收站，未实测受限文件系统用例。结果不代表窗口交互或发布包验收。

加入单实例后，x64 调试构建中 102 项通过。四个进程并发转交含中文及 emoji 的相对路径，另一个配置目录中的工作台不收这些请求。补充验证了半途断开、退出后立即重开和拒绝转发系统命令。管道遵循 [Windows 本地命名管道访问控制](https://learn.microsoft.com/windows/win32/ipc/named-pipe-security-and-access-rights)，双方在传送路径前核对程序、会话、登录身份和提升状态。监听线程处理 [ConnectNamedPipe](https://learn.microsoft.com/windows/win32/api/namedpipeapi/nf-namedpipeapi-connectnamedpipe) 的先连接情况，退出时按 [CancelIoEx](https://learn.microsoft.com/windows/win32/api/ioapiset/nf-ioapiset-cancelioex) 约定等到读写完成才释放缓冲区。

窗口深色标题栏和系统材质的版本判断分别依据 [DWMWINDOWATTRIBUTE](https://learn.microsoft.com/windows/win32/api/dwmapi/ne-dwmapi-dwmwindowattribute) 与 [DWM_SYSTEMBACKDROP_TYPE](https://learn.microsoft.com/windows/win32/api/dwmapi/ne-dwmapi-dwm_systembackdrop_type)。较旧系统使用纯色背景。

## 批次日志

普通解压仍使用暂停版 v1、运行版 v2，智能和深度解压使用 v5、v6 并记录 mode。保留旧版对未知 v3、v4 数据的拒绝，不把未知数据当作损坏记录。这样旧程序也不会把新模式当作普通解压继续。每次开始或暂停都更新修订标识，跨窗口的旧确认无效。2026-12-29 复跑 103 项通过，其中新用例检验了三种解压模式的暂停、运行中断、继续、拒绝中途改变模式和最终取走。

成组深度解压的所有待处理输入属于同一个引擎会话。v6 日志通过单条 allDeep 标记同步登记整组，避免崩溃后把同一分卷集合的一部分误报为未开始。2026-12-29 复跑 104 项通过，确认该标记仅对尚未单项派发的深度批次有效。

## Windows 集成设置

native/src/integration 的后台任务通过 associations::settings 读取与提交设置。formats 仅返回静态格式元数据。窗口和新服务都检查 QING_ZIP_ISOLATED，隔离模式不读取注册表状态，不发起设置变更。单独的“使用 qing-zip 打开”入口沿用旧版值格式，仅在三个值与当前程序完全匹配时允许移除。其他安装副本或无法确认归属的值保持原样。文件关联保存时先在同一登记锁内重新检查已登记的格式集合，状态改变时保留草稿并要求刷新。

## 启动与来源核对

普通打开最多 1024 项，右键任务单次最多 128 项。超过上限或等待队列已满时整组拒绝。窗口通过 instance::take_pending_launch_issues 获取数量、位置和有限的来源摘要。路径无效不影响其他有效的归档、文件夹或解压任务。第二实例沿用同用户、同会话、同权限和同程序身份校验，隔离运行与常规运行使用不同的命名管道。Unicode 无法往返转换时绝不以替换字符打开其他文件。

文件压缩保持原组语义，完整来源进入 take_pending_compression_files，全部无效返回错误，部分有效的选择只进入 take_pending_partial_compressions。每份待核对草稿包含尚可使用的来源和同组诊断，工作台必须先提示用户确认。资源管理器的 COM 选择检查仍独立执行。更早阶段无法获取选择时不构造部分压缩命令。

批量深度解压的回收确认保留每个原包的修订。工作线程取得原有原包保护句柄后，在启动引擎前再次核对数量、顺序、路径和修订。非普通输入、位置变化或内容替换会中止处理。隔离模式禁止回收。

2026-12-29 以 x64 调试构建复跑 tests/native-safe.ps1，111 项通过，43 项未运行。新增测试覆盖静态关联归属、回收前原包修订、混合有效和无效选择、来源位置、上限、第二实例跨进程交接与配置隔离。未运行真实用户关联变更、回收、安装或受限文件系统用例。

## 命令映射

| 原入口 | 归属 |
| --- | --- |
| `updates::check_for_updates` | Rust 同名服务 |
| `updates::open_update_page` | Rust 同名服务 |
| `browse_local` | Rust 同名服务 |
| `probe_local_directory` | Rust 同名服务 |
| `plan_compression_outputs` | Rust 同名服务 |
| `local_streams` | Rust 同名服务 |
| `preview_extract_conflicts` | Rust 同名服务 |
| `preview_sync_deletions` | Rust 同名服务 |
| `project_extraction` | Rust 同名服务 |
| `preview_archive_names` | Rust 同名服务 |
| `password_book::password_book_list` | Rust 同名服务 |
| `password_book::password_book_get` | Rust 同名服务 |
| `password_book::password_book_save` | Rust 同名服务 |
| `password_book::password_book_delete` | Rust 同名服务 |
| `associations::quick_menu::quick_extraction_settings` | Rust 同名服务 |
| `associations::quick_menu::set_quick_extraction` | Rust 同名服务 |
| `open_archive` | Rust 同名服务 |
| `extract_archive` | Rust 同名服务 |
| `create_zip` | Rust 同名服务 |
| `deep_extract::recovery_folders` | Rust 同名服务 |
| `deep_extract::recycle_recovery_folders` | Rust 同名服务 |
| `deep_extract::suggest_recovery_folder` | Rust 同名服务 |
| `pick_files` | Rust 同名服务 |
| `home_intake::inspect_home_archive` | 直接返回 Intake |
| `home_intake::pick_home_files` | Rust 同名服务 |
| `home_intake::source_kinds` | Rust 同名服务 |
| `pick_folder` | Rust 同名服务 |
| `pick_save` | Rust 同名服务 |
| `pick_copy_save` | Rust 同名服务 |
| `pick_files_for_zip` | Rust 同名服务 |
| `start_operation` | Rust 同名服务 |
| `startup_listing::start_queued_archive_listing` | Rust 同名服务 |
| `dropped` | Rust 同名服务 |
| `open_tools` | GPUI 工具窗口 |
| `pick_combined_save` | Rust 同名服务 |
| `app_version` | Rust 同名服务 |
| `checksum_algorithms` | Rust 同名服务 |
| `current_executable` | Rust 同名服务 |
| `startup_path` | Rust 同名服务 |
| `pick_archive_save` | Rust 同名服务 |
| `appearance::set_appearance` | Win32 DWM 窗口外观 |
| `window_snap::set_snap_button_bounds` | Win32 原生窗口框和系统贴靠 |
| `window_action` | GPUI 窗口事件 |
| `window_maximized` | GPUI 窗口状态 |
| `cancel_and_close` | Rust 同名服务 |
| `batch_resume::set_batch_resume_running` | Rust 同名服务 |
| `batch_resume::begin_batch_resume_run` | Rust 同名服务 |
| `batch_resume::admit_batch_archive` | Rust 同名服务 |
| `batch_resume::load_batch_resume` | Rust 同名服务 |
| `batch_resume::backup_damaged_batch_resume` | Rust 同名服务 |
| `batch_resume::save_batch_resume` | Rust 同名服务 |
| `batch_resume::take_batch_resume` | Rust 同名服务 |
| `nested::nested_sessions` | Rust 同名服务 |
| `nested::close_nested` | Rust 同名服务 |
| `nested::external_edits` | Rust 同名服务 |
| `nested::inspect_external_edit` | Rust 同名服务 |
| `nested::finish_external_edit` | Rust 同名服务 |
| `editor_process::pick_editor` | Rust 同名服务 |
| `edit_copies::retained_edits` | Rust 同名服务 |
| `edit_copies::save_retained_edit` | Rust 同名服务 |
| `verification::revoke_archive_verification` | Rust 同名服务 |
| `jobs::operation_status` | Rust 同名服务 |
| `jobs::wait_operation` | Rust 同名服务 |
| `jobs::take_archive_listing` | 直接转移目录所有权 |
| `jobs::cancel_operation` | Rust 同名服务 |
| `jobs::forget_operation` | Rust 同名服务 |
| `drag::start_drag_preparation` | Rust 同名服务 |
| `drag::cancel_drag_preparation` | Rust 同名服务 |
| `drag::finish_drag` | 窗口线程 OLE 拖出 |
| `drag::discard_drag` | Rust 同名服务 |
| `desktop::known_folders` | Rust 同名服务 |
| `desktop::reveal_path` | Rust 同名服务 |
| `desktop::copy_archive` | Rust 同名服务 |
| `desktop::save_archive_as` | Rust 同名服务 |
| `desktop::clipboard_paths` | 使用原生 HWND |
| `desktop::clipboard_directory` | Rust 同名服务 |
| `desktop::discard_clipboard_export` | Rust 同名服务 |
| `desktop::publish_clipboard_export` | 使用原生 HWND |
| `recycle_paths` | Rust 同名服务 |
| `desktop::list_directory` | Rust 同名服务 |
| `associations::folder_menu_enabled` | Rust 同名服务 |
| `associations::set_folder_menu` | Rust 同名服务 |
| `associations::file_menu::file_compression_menu_enabled` | Rust 同名服务 |
| `associations::file_menu::set_file_compression_menu` | Rust 同名服务 |
| `instance::take_pending_folders` | Rust 同名服务 |
| `instance::take_pending_compression_files` | Rust 同名服务 |
| `associations::association_status` | Rust 同名服务 |
| `associations::set_file_associations` | Rust 同名服务 |
| `associations::open_default_apps` | Rust 同名服务 |
| `preview::preview_policy_token` | Rust 同名服务 |
| `preview::preview_entry` | Rust 同名服务 |
| `preview::preview_thumbnails` | Rust 同名服务 |
| `preview::open_archive_image` | Rust 同名服务 |
| `preview::clear_preview_cache` | Rust 同名服务 |
| `instance::take_pending_archives` | Rust 同名服务 |
| `instance::canonical_archive_path` | Rust 同名服务 |
| `instance::take_pending_shell_extractions` | Rust 同名服务 |

## 嵌套会话的归属、保存与关闭

- `nested-open` 回执的 `created` 由后端分配。工作台首次列出内层包后调用 `accept_opened`。失败或取消时只对本次新建的会话调用 `release_unopened`，核对会话、路径、原始内容、关联任务、子会话与窗口引用后回收。复用会话和已变更的副本继续保留。
- 双栏管理器持有可克隆的 `SessionLease`，会话列表给出实际父包和成员路径、可观测的编辑进程状态。关闭预检 `plan_close` 计算所选标签的依赖分支，关闭其他标签会保留活动分支及其祖先。最终关闭仍由后端再次检查。
- `external-save` 与 `nested-save` 均按写入顺序返回 `written_parents`。逐层保存中断后，失败回执也会包含已提交的层级，避免错误地刷新其他归档。外部编辑结束始终保留副本，启动进程已退出也不代表其他编辑窗口已经关闭。
- 恢复外部工作副本时，列表中的 `selected_revision` 只对本次选择有效。导出前再核对副本，来源变化要求重新选择。已有持久化索引兼容，无需迁移。

独立回归已扩展至 117 项。嵌套、窗口交接、写回冲突和外部编辑的文件核对与复测入口见[工作副本与原包保护](../docs/native/sessions.md)。

## “使用 qing-zip 打开”入口

安装器在新建窗口前处理 --register-open-menu 和 --unregister-open-menu，只接受单个开关，使用当前程序路径。完成和无需更改都返回 0，无法核对归属或修改失败返回非零。--unregister-owned-associations 仍会优先移除可确认归属的打开入口，随后单独注销该入口可以安全重复执行。

工作台设置、安装开关及原 obz.exe shell-enable / shell-disable 共用同一份当前用户保护逻辑。先取得与旧版相同的用户互斥锁，再核对菜单名称、图标和打开命令的原始 REG_SZ 字节以及子项数量。其他程序路径、未知值、委托命令或额外子项都会停止操作。仅修改这三个值，安装时命令最后写入，卸载时命令最先撤下。移除键之前核对它已为空。发生中途错误时按反序还原仍符合本次操作的内容。外部程序接管后不重新写入。不会启动 reg.exe，不清除历史产品子树，不改格式默认程序。shell_menu_plan 继续提供只读命令表示。

本轮仅运行内存模拟、命令生成、开关解析和独立测试互斥锁。使用 qzip-rs 的精确测试名称 services::open_menu::tests 下四项、services::tests::shell_plan_only_uses_owned_per_user_keys、services::tests::explorer_commands_use_shell_compatible_paths 及 services::registration_lock::tests 下的独立互斥用例，共 7 项。桌面两项 settings 模拟测试亦通过。未读写本机注册表，未执行注册、卸载或系统关联操作。真实安装生命周期以及不使用本程序互斥锁的其他进程并发操作仍需在获准环境验证。

# 格式图标与集成归属

2026-12-29 · Windows x64 · Debug · S04–S07

本轮在 [菜单专项复核](menu-review.md) 的基础上，补足图标、默认应用、便携副本和安装器的保护。S04、S05、S06 仍为部分验证。S07 的实际安装、升级和卸载未运行。源码分支为 `rewrite/gpui-native`，没有在工作主机上应用任何系统集成设置。

## Windows 中何时会看到新图标

新版程序图标继续用于应用本身、菜单和快捷方式。归档文件另有五类文档图标。界面内的文件图标由 GPUI 绘制，Windows 资源管理器的选图还受默认应用、系统缓存及缩放比例影响。

| Windows 文件类型 | 候选 ProgID | 程序目录下的文件 |
| --- | --- | --- |
| .zip、.zipx | `QingZip.Zip.1` | `assets/icons/zip.ico` |
| .7z | `QingZip.SevenZip.1` | `assets/icons/7z.ico` |
| .rar | `QingZip.Rar.1` | `assets/icons/rar.ico` |
| .tar、.tgz、.tbz、.tbz2、.txz、.tzst、.tlz | `QingZip.Tar.1` | `assets/icons/tar.ico` |
| 其他已支持注册的扩展名 | `QingZip.Archive.1` | `assets/icons/archive.ico` |

Windows 通常按末尾扩展名判断关联。`.tar.gz` 与普通 `.gz` 共用通用归档图标。目录中的五个 ICO 各有 12 档。构建时生成 SHA-256 表，程序启动时只记录这份表。进入关联设置及保存前才读取图标并校验，每个文件最大 4 MiB。缺失、读取失败或摘要不符时，该类可回退到主程序图标。校验不会删除或替换文件。

* 新增候选项或明确使用“修复”时，已验证的资源才能启用独立类型图标。一次普通勾选不会迁移此前已注册的共享候选项。自动安装继续保留 `OpenArchive.Archive` 和 `Applications\qing-zip.exe`。
* 保存前核对 Explorer 的 UserChoice、用户扩展名默认值及合并后的类视图。被更高优先级选择遮住的旧默认项也保留对应处理程序。编辑候选项不会写入这些默认值。由旧共享项或其他应用默认打开的文件，外观可能保持原样。
* 显式切换程序副本会更新归属明确的本产品命令和图标路径。原有图标被用户自定义、命令更换、注册类型不同或存在其他执行代理时，不会覆盖相应记录。写入后再次核对，失败只恢复仍与本次写入一致的值。无法完全恢复时提示重新检查。
* 卸载以旧共享标记、当前可执行文件的精确命令和直接执行路径作为共同凭据。每个类型还要核对自己的归属、命令和代理。只移除符合记录的本程序值，保留自定义图标、Windows 默认选择和未知值。选中其他默认应用后，曾经保留的自有类型可在下次手动保存时清理。

## 右键请求与安装行为

快速解压沿用原始交付次序。原始回执有空间时保留两个动词，准备执行时合并相同来源、目标、模式的任务，以保留原包为准。容量不足则整批拒绝新任务，仍逐一核对请求，将同一进程所有匹配的待处理项改为保留。超过 128 项的保留请求只做普通路径文本比对，不打开文件或添加任务。可识别盘符与分隔符差异，保留路径中其余字符的大小写。合并与整批拒绝分别提示。已经启动的任务无法追溯修改，独立右键进程之间也不共享此队列。普通打开请求的单实例通道不会转交右键解压。

文件和文件夹压缩的确认页与执行计划同时核对各自菜单与 COM 类的归属。仅剩类记录时仍能识别原程序。归属冲突、未标记的现有服务器以及被其他代理接管的入口会阻止接管。旧版单选目录命令只能由原路径的程序升级。

同一份 NSIS 脚本为旧版保留原命令，新增操作仅供原生分支使用。预选右键压缩前会检查安装记录、菜单归属、目录命令和两个服务类。写入前应用会再次核实。

| 原生安装操作 | 保护与结果 |
| --- | --- |
| `--install-native-open-with` | 首次安装提供常用格式。明确关闭时保留关闭选择。升级仅给已核实的同一份程序补齐缺失的应用字段，其他副本、损坏的类型记录和不明设置会保留并报告。 |
| `--install-compression-menus` | 不接管其他副本。文件入口未启用时，撤回本次可确认的文件夹入口改动。 |
| `--install-quick-menu` | 保留已经核实的本副本偏好。共享偏好为回收原包且尚无正常入口时，需用户在应用设置中确认，安装器不新建会回收原包的命令。 |
| `--install-native-shortcut` | 同名项需匹配本副本记录、路径、卷与文件标识及内容才能算成功。缺少记录或用户自定义的同名项保持原样。 |
| `--uninstall-native-shortcuts` | 仅在文件和记录都能核对时移除。文件移除后再次确认记录，保留并发改动。 |

安装器脚本把程序文件部署与可选入口分别处理。部分入口未完成时，显示具体项目，完成页提示“已安装，部分入口未启用”，退出码设为 3。程序文件已经部署，这一步不会回滚它们。静默模式同样设置此状态。退出码及完成页属于代码检查结论，仍需隔离实机验证。

## 验证记录

以下四组测试独立运行。此前 [菜单复核](menu-review.md) 的 39 项与本轮有重合，不能直接相加。

| 证据文件，位于 `evidence/desktop/logs/` | 本轮结果 | SHA-256 |
| --- | --- | --- |
| `s07-pure-02-1518.log` | 55 项通过，182 项过滤 | `9c697325a8406794840a33ec0ad4d4e20c7fedfe3914a384ec540ed7978d4662` |
| `s07-icons-01-1518.log` | 14 项通过，4 项过滤 | `58b96d1aee57ccf60e03ea6f47dc04c39349cfed7bf330f688fbe4ecde5f4ddc` |
| `s07-structure-03-1518.log` | 2 项 Python 结构测试通过 | `deeffb8722d34d200c47fd6741430151b99f37323bc387fc3c26f6b54b27cae3` |
| `s07-envelope-01-1518.log` | 1 项 NSIS 生成、解包与比对通过 | `fa4ad8af85369bacc481114dcd907e9a77d7490ad64c8fa49cc07de5589878d2` |

桌面服务的 55 项包括 3 项图标映射与摘要、10 项类型候选、7 项既有关联恢复、19 项文件与目录及快速菜单、6 项队列、7 项设置及安装选择、3 项快捷方式记录。使用内存注册表和构造的文件标识，未创建快捷方式或访问实际用户关联。

部署器的 14 项使用内存清单与合成摘要。覆盖 0.18.0 和原生旧包升级、旧卸载器拒绝、5 个 ICO 单独缺失修复、同名无归属文件拒绝接管、保留用户修改，以及逐项注入 10 次文件切换和 2 次登记失败并恢复原值。没有执行部署器入口。

脚本结构测试核对预选条件、原生与旧版命令分支、集成报告、直接文件和注册表操作限制。另对 `64d6611` 提交前后脚本按 `NATIVE_GPUI` 条件排除原生分支，剩余 284 行完全一致。本轮未在主机上执行安装、升级、卸载、真实 Explorer、注册表修改、事务、备用数据流、重解析点或其他特殊文件系统测试。

首次完整打包检查中，NSIS 3.11 的 `/SAFEPPO` 把警告消息中的换行展开成了实际的两行，原先按物理行查找变量会拒绝这一合法输出。`8e9d27b` 将检查限定在报告区段内的同一条带引号警告消息，变量移至其他命令仍会被拒绝。重新核对 17 个操作，使用 Debug 构建导出的 12 档应用图标和合成文件清单生成临时安装包，解包比对通过。此项检验安装包结构，未执行安装程序。

## 安装回执与实机验收范围

`5cec1bf` 在登记失败、逐项撤销后重新读取完整安装记录。如果未修改的字段也发生变化，或最后一次读取失败，保留并发修改并提示“未能完整恢复安装信息”。`cd04935` 区分主动关闭打开方式和无法核实归属，安装过程不请求设置界面才有的显式接管。旧版安装器仍使用 `--install-open-with`。

以下均为 2026-12-29 Windows x64 的独立测试。日志位于 `evidence/desktop/`。表内部分案例与前面的验证重合。

| 文件 | 结果与边界 |
| --- | --- |
| `s07-registration-01-1518.log` | 内存登记 3 项通过。安装与卸载双向失败、撤销中外部变更、回读失败。 |
| `s07-native-open-01-1518.log` | 内存关联 16 项通过。覆盖合法和损坏的关闭选择、他方归属、补齐缺失字段、写入期间改为关闭、受损格式及既有菜单保护。 |
| `s07-native-script-02-1518.log` | 2 项脚本静态检查通过。核对原生与旧版开关，拒绝错误替换原生登记命令。 |
| `s07-native-envelope-01-1518.log` | 1 项合成安装包往返通过。检查 NSIS 3.11 展开脚本、内外两层文件、引导程序和图标。 |

本轮真实候选 `62187cb` 的 `dist/ab-workbench-9/build.json` 摘要为 `83351e3c3ab60d2bcf3d00153801b61dae2a01829d698ef4bc2af29a20ad1d1d`。构建流程的 `inspect_installer` 用已核对的 7-Zip 在临时目录展开安装包和内嵌卸载器，对照便携清单、部署助手、插件、PE 和图标。`audit-native-build.py --icons` 再核对图标。两者都没有启动安装器或卸载器。不能据此认定安装、升级和卸载已通过。

真实验收需先获得明确许可并指定可丢弃的 Windows x64 环境。每一组使用独立快照和合成数据，登记操作前后只记录测试配置、受管文件摘要、模拟第三方标记和本产品入口。每组保存进程退出码、可见提示、日志与差异，随后从干净快照开始下一组。

| 组别 | 应核对的结果 |
| --- | --- |
| 新装和自定义选项 | 逐个检查开始菜单、桌面快捷方式、打开方式、打开及压缩菜单、一键解压。检查用户默认应用不变，默认不新增回收原包的动作。 |
| 明确关闭、其他副本、同名冲突 | 合法关闭偏好仍关闭。其他副本、同名自定义快捷方式及不明登记均不被接管。入口未能设置时交互和静默安装都应报告退出码 3，程序仍可启动。 |
| 升级和修复 | 用已核验的 0.18.0 x64 和上一版原生包分别升级。保留用户数据、文档、其他应用入口和关闭偏好。缺失受管资源按清单补齐，用户修改过的文件不被覆盖。 |
| 取消、占用、失败、中断 | 对照原文件及登记，核对失败阶段、恢复结果和保留备份的位置。恢复不完整时应明确提示并阻止下一轮盲目部署。 |
| 卸载 | 对照归属逐项清理。验证程序或运行时缺失、被更改时不会启动未经核实的组件。检查用户数据、第三方文件和入口仍保留，未清理项有提示或日志。 |

上述矩阵尚未运行。常规安装验收不包含备用数据流写入、事务或特殊文件系统边界的额外测试。工作主机不执行安装及系统关联变更。

## 复跑

本轮使用隔离配置、同一工作树内的新临时目录、离线依赖和单线程测试进程。以下命令适用于本轮已复核的代码，使用单独的 PowerShell 进程，先将 `$stage` 指向本轮新建的工作目录。`--exact` 后只传完整测试名。对其他修订复跑前先核对名单与实际测试体。

```powershell
$ErrorActionPreference = 'Stop'
$env:QING_ZIP_ISOLATED = '1'
foreach ($key in 'TEMP','TMP','TMPDIR','APPDATA','LOCALAPPDATA') {
    $location = New-Item -ItemType Directory -Path (Join-Path $stage $key)
    [Environment]::SetEnvironmentVariable($key, $location.FullName, 'Process')
}
$target = Join-Path $stage 'target'
$desktop = @(git show 6f061ae:obz-gui/tests/native-safe.txt | Where-Object {
    $_ -cmatch '^(associations::(simulated|format_icons|setup|settings|shortcuts::ownership|quick_menu)|instance::shell)::'
})
if ($desktop.Count -ne 55) { throw 'Unexpected desktop test list' }
$desktop += @(
    'associations::simulated::setup::native_setup_reports_foreign_open_with_but_honors_explicit_opt_out'
    'associations::simulated::setup::native_setup_only_adds_missing_application_fields_and_honors_late_opt_out'
)
cargo test --locked --offline --manifest-path qzip-gui/Cargo.toml --lib --jobs 2 --target-dir $target -- --test-threads=1 --exact @desktop
$deploy = @(
    'tests::legacy_catalog_matches_pinned_release_shape'
    'tests::absent_metadata_never_confers_ownership'
    'tests::reject_foreign_registration_version_and_stale_uninstaller'
    'tests::reject_unknown_or_ambiguous_paths_even_when_the_record_claims_them'
    'tests::validate_ordinary_directory_and_package_names_as_strings_only'
    'tests::registration_rolls_back_each_partial_write_in_both_directions'
    'tests::registration_rechecks_the_complete_snapshot_and_preserves_concurrent_edits'
    'tests::registration_rechecks_untouched_fields_and_read_errors_after_rollback'
    'tests::upgrade_handles_retired_files_and_preserves_user_content'
    'tests::missing_file_can_be_repaired_but_user_changes_block_overwrites'
    'tests::any_file_failure_or_registration_failure_undoes_in_reverse_order'
    'tests::rollback_reports_conflict_and_continues_with_all_other_backups'
    'tests::icons::both_generations_upgrade_but_only_the_matching_package_can_uninstall'
    'tests::icons::preserve_custom_icons_and_refuse_adoption_even_for_identical_bytes'
    'tests::icons::failed_icon_updates_or_receipt_writes_restore_the_exact_previous_release'
)
cargo test --locked --offline --manifest-path scripts/native-deploy/Cargo.toml --bin qing-deploy --jobs 2 --target-dir $target -- --test-threads=1 --exact @deploy
python -B -X utf8 scripts/test-native-release.py -v Configuration.test_native_default_compression_guards_partial_owners_without_changing_legacy Configuration.test_native_installer_rejects_unreviewed_integration_and_direct_changes
```

已按[打包说明](packaging.md)准备离线编译器及图标时，可另运行 `python -B -X utf8 scripts/test-native-release.py --nsis $nsis --icon $icon Package.test_setup_payload_round_trip -v` 复核安装包结构。

## 对应实现

- `13c9b55`、`df0332f` 接入构建图标摘要、候选规划、默认应用保护、注销与回读。
- `bc0bb43`、`d979ace` 处理队列容量、保留原包和菜单归属。
- `911ca71`、`f049dd9`、`6f061ae`、`64d6611` 覆盖安装清单、入口、快捷方式和安装结果。

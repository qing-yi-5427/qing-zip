# qing-zip 原生 Windows x64 构建与验收

这些步骤在完整的原生重构源码树运行。默认生成版本号与源码一致的本地 Release 包，不会启动安装程序、升级已有安装、注册关联、签名、推送或发布。

## 构建工具

需要 Windows x64、Rust MSVC 工具链、Visual Studio C++ 构建工具、Windows SDK 与 `fxc.exe`、Git、Python 3.11 以上和完整的 NSIS 官方 ZIP 解压目录。脚本从 `native/Cargo.toml` 读取版本，并核对 `qzip-gui`、`qzip-rs`、`native-model` 三份清单中的名称与版本。从 `native/release.toml` 读取 x64 硬化配置。不能在启动构建前通过环境变量覆盖 Rust 编译标志。自 0.20.3 起，打包脚本核对全部目标编译标志后，仅在构建子进程中用 Cargo 的编码参数传入这些标志、分发模式和路径映射。源码目录、Cargo 缓存和用户目录分别映射为 `/qing-zip`、`/cargo` 和 `/user`。链接器使用 `/Brepro` 和 `/PDBALTPATH:%_PDB%`。构建时检查主程序、命令行、工作进程和安装助手是否包含这些本机目录的完整路径。该检查不能替代两份独立构建的逐字节比对。

`scripts/native-nsis.json` 保存普通发行 ZIP 和其中十个文件的 SHA-256。可在解压前用 `python -X utf8 scripts/native_nsis.py .\tools\nsis-3.11.zip` 离线核对。换用其他版本前，先复核对应许可、引导程序、插件及脚本展开结果。

| 官方分发目录 | ZIP 的 SHA-256 | 本轮验证 |
|---|---|---|
| [NSIS 3.11](https://sourceforge.net/projects/nsis/files/NSIS%203/3.11/) | `c7d27f780ddb6cffb4730138cd1591e841f4b7edb155856901cdf5f214394fa1` | 对照官方 ZIP 和已有的本地工具目录，用本机 3.11 编译并离线解包 |
| [NSIS 3.13](https://sourceforge.net/projects/nsis/files/NSIS%203/3.13/) | `ba63dffc4410ee89193e1cb5a41989991bd77c61068da17e3156d136b7b0b3d8` | 对照官方 ZIP 和旧版工作流固定的摘要，未运行该版本的编译器 |

首次调用编译器前会核对入口程序、`Bin` 中的实际编译器和 zlib、`COPYING`、三个插件、两个位图及 LZMA 引导程序。安装包解包后将三个插件和向导位图逐字节与该版官方 ZIP 对照。`build.json` 中的 `nsis.version` 和 `nsis.distribution` 记录对应版本、来源和输入摘要。校验范围限于上述文件，未覆盖所有编译器头文件或验证发布者签名。

```powershell
. .\scripts\native-env.ps1
python -X utf8 scripts/build-native.py --plan
python -X utf8 scripts/build-native.py --nsis .\tools\nsis-3.11
```

`native-env.ps1` 只在当前构建进程定位 Windows SDK。首次构建需要取得原生应用、引擎和安装辅助程序的锁定依赖及 7-Zip、NanaZip 的固定上游源码。Cargo 缓存已就绪时，可使用 `--offline` 并通过 `--source-cache` 提供现成源码缓存目录。缓存根目录可直接放 `7z2606-src.7z`、`NanaZip-7.0.1882.0-source.zip`，也可分别放入 `7zip-26.06`、`nanazip-7.0.1882.0` 子目录。只读取明确传入的缓存，核对固定 SHA-256。

```powershell
python -X utf8 scripts/build-native.py --offline --source-cache .\tools --nsis .\tools\nsis-3.11
```

桌面程序的 Cargo 工作区位于仓库根目录，使用根目录的 `Cargo.lock`。这样 Cargo 可以相对工作区记录本地依赖，减少检出路径影响。普通调试默认输出到 `target/debug`。沿用 `native/target/debug` 时显式指定 `--target-dir native/target`。命令行、模型库、桌面服务和安装助手各自的独立构建继续使用各自的锁文件。

## GPUI 构建输入

`scripts/native_gpui.py` 从本机 Cargo 缓存读取锁定的 [gpui 0.2.2](https://static.crates.io/crates/gpui/gpui-0.2.2.crate)。它在 `native/target` 下按有序补丁摘要创建短路径的独立副本，按顺序应用九份补丁。`native/patches/gpui-0.2.2-d3d.patch` 复用经过特性检查的 Direct3D 设备和即时上下文。`native/patches/gpui-0.2.2-drop.patch` 改进 Windows 文件拖入、数据释放和取消处理。`native/patches/gpui-0.2.2-cjk.patch` 让常见中文标点跟随相邻文字换行。极窄区域仍允许强制折行，不改变上游文本、字形索引和省略行数。`native/patches/gpui-0.2.2-directwrite.patch` 按 [DirectWrite 字体集合约定](https://learn.microsoft.com/en-us/windows/win32/api/dwrite_3/nf-dwrite_3-idwritefactory3-getsystemfontcollection)先读取系统字体集合，读取失败或没有所需字族时仍强制更新。字体缓存服务的变更通知可能存在延迟。

`native/patches/gpui-0.2.2-frames.patch` 让 Windows 刷新线程在没有绘制需求时等待。视图更新、逐帧回调、布局完成和输入均可唤醒线程。相邻帧继续使用原 DWM 等待，后续的 `native/patches/gpui-0.2.2-idle.patch` 将 Windows 活跃窗口在最后一次输入后重复呈现相同画面的时间从一秒缩短至 125 毫秒。内容更新和动画回调仍可独立请求下一帧。空闲时每秒检查设备状态。`native/patches/gpui-0.2.2-restore.patch` 核对最小化后首次恢复时的绘制尺寸。相同尺寸沿用原有缓冲区。

后续三份补丁分别处理图形设备重建、拖入被拒时的返回值和标题栏命中。`recovery` 在图形设备重建后通知窗口并重试绘制资源初始化。`drop-result` 让被拒绝的投递向 Windows 返回无操作。`titlebar` 使用当前指针位置判断命中，保留 Windows 标题栏拖动、双击和系统按钮行为。脚本核对每个补丁的前置版本和修改后摘要，旧版按原配置复核。

不会修改 Cargo 缓存、用户配置或系统图形设置。副本的 183 个文件会逐一核对，已存在的目录若不符合预期，脚本会停止并保留现场。

`build-native.py` 自动完成准备、检查与构建。若要单独核对离线准备过程，先用 `cargo fetch --locked --manifest-path native/Cargo.toml --target x86_64-pc-windows-msvc` 预取尚未缓存的内容。已缓存的主机可直接执行 `python -B -X utf8 scripts/native_gpui.py`。`--plan` 仅展示构建命令和补丁摘要，不创建目录。

脚本在 GPUI 程序的构建和对照依赖图命令中显式传入生成的 `gpui-override.toml`。其相对路径从[配置文件所在目录的父目录](https://doc.rust-lang.org/cargo/reference/config.html#config-relative-paths)计算。[Cargo 的 paths 覆盖](https://doc.rust-lang.org/cargo/reference/overriding-dependencies.html#paths-overrides)要求保留原依赖图。脚本核对覆盖前后的完整目标依赖树和启用的特性，随后从 [Cargo 编译消息](https://doc.rust-lang.org/cargo/reference/external-tools.html#compiler-artifacts)核实所选清单、源文件、目标与 Release 设置。CLI、工作进程与安装辅助程序不会引入这项覆盖。单独运行普通 `cargo build` 仍使用原版 GPUI。

```powershell
python -B -X utf8 scripts/build-native.py --offline --build-only
python -B -X utf8 scripts/build-native.py --offline --package-only --source-cache .\tools --nsis .\tools\nsis-3.11
```

上述两步可合并为一次默认构建。`--build-only` 生成三个程序并在 `native/target/hardened/provenance/` 保存按内容摘要命名的 JSON 回执。编译前后比较程序源码、资源、供应商目录、清单、锁文件、构建配置、主要构建脚本和 GPUI 副本。输入变化会中断，建议在稳定源码上重跑。只从 `native/target/hardened/x86_64-pc-windows-msvc/release` 取用产物。

`--package-only` 跳过三个应用程序的编译。必须有同一输入及三份二进制 SHA-256 完全一致的回执。无回执、回执损坏或本地文件变化时重新执行 `--build-only`。不能直接复用旧版构建或手动调用 Cargo 的输出。`build.json` 的 `provenance` 记录实际清单、源树摘要、GPUI 上游和改动摘要、程序摘要及回执标识。当前回执版本为 2，`provenance.gpui.patches` 逐项包含补丁和每个源码文件修改前后的摘要。仅接受审核过的完整补丁序列。复查旧介质时按其原始序列核对，不能把旧回执用于当前构建。回执用于发现可信本地构建中的混用，不提供数字签名，也不证明工具链、操作系统和每个上游依赖均可逐字节复现。

每次打包都会在独立临时目录编译 `scripts/native-deploy`，将本次便携版的文件清单和版本嵌入安装辅助程序。它使用相同的 x64 硬化配置，依赖名称、版本、来源与校验和必须全部包含在本次发行的许可审核范围。

## 输出与保护措施

默认目录为 `dist/<version>-native-x64`。也可用 `--output-directory` 指定一个尚不存在的新目录。脚本在同一父目录临时组装，全部校验成功后才将完整目录改为目标名称。已有目标会保留。便携目录供本地核验，三个文件各配一份 SHA-256。

| 文件名后缀 | 内容及核验 |
| --- | --- |
| `-portable.zip` | 仅根目录三个自有 EXE、审核过的运行时、许可、图标与说明。每个文件按路径及摘要核验，压缩包通过 CRC 读取检查。 |
| `-setup.exe` | 每用户 NSIS 安装器。从 GPUI 的图标生成目录中只选图像数据与 EXE 一致的资源，保留完整版本字符串。安装与卸载使用同一份具体文件清单。通过已核验的 7-Zip 离线拆包，逐文件与便携版比对。只允许额外的四个 NSIS 资源、卸载程序及安装辅助程序。再次拆开卸载程序复核内嵌辅助程序与四个资源完全一致。 |
| `-engine-sources.zip` | 固定版本的 7-Zip 与 NanaZip 对应源码、来源、NanaZip 补丁、修改版 lzma-rust2 源码与修改记录。核对归档成员集合及字节。修改后的 ZPAQ 源码保存在便携版的 `runtime/zpaq/sources.zip`。 |
| `build.json` | 起止 Git 提交、工作区是否含未提交改动、构建模式与命令、输入摘要、自有程序 PE 保护元数据、运行时版本和 PE 导入、依赖版本、安装器资源和测试范围。该文件保留在本地构建目录。 |

三个自有 EXE 均须通过 x64 PE 机器类型、子系统、ASLR、重定位、DEP、高熵地址、CFG 元数据、CET 兼容位、可写可执行节及导入表审核。拒绝旧应用 DLL 启动器、私有 CRT、浏览器或 JavaScript 宿主。检查 PE 元数据无法证明硬件实际启用了保护机制。工具不会改写第三方预构建二进制。

`scripts/native-payload.txt` 列出已审核的 66 个便携版文件。新增的 5 个资源管理器图标位于 `assets/icons`，分别对应 ZIP、7z、RAR、TAR 与其他格式。每份包含 16 至 256 像素的 12 幅 PNG。构建程序将这组图标的 SHA-256 按固定顺序编入主程序。打包时逐一核对文件、顺序和尺寸，在构建记录中写入每档摘要。历史构建按所属 Git 提交的文件清单单独核验。任何增加、缺失、重复、大小写冲突和路径重定向都需要处理后才能打包。变更清单前请先审核运行时来源、许可证、历史文件退役与升级保护。原生版本之间移除路径时，要在 `scripts/native-deploy/src/catalog.rs` 明确记录历史归属，否则旧版安装记录可能不再被接受。

`scripts/native_runtime.py` 在组装完成后再次核对 32 个运行时文件。引擎版本为 7-Zip 26.06、NanaZip 7.0.1882.0、CPython 3.14.10 和 ZPAQ 7.15。PE 清单含 15 个 x64 EXE、DLL 和 PYD，另有 7-Zip 官方 x64 分发中的 `7z.sfx`。该模板为 x86 独立程序，与 0.18.0 一致，仅供创建自解压包使用。打包步骤校验原始模板摘要与 PE 类型。NSIS 引导程序的指令集与应用程序、辅助程序分别检查，不要将所有 PE 描述成 x64。

`build.json` 中 `runtime.images` 记录 PE 的普通和延迟导入表。`adjacent` 列出在同目录可找到的导入名，不能证明 Windows 最后加载了哪份 DLL。`nsis.bootstrap` 分别列出安装器、卸载器和三个插件的机器类型及导入表，五者必须一致。当前 NSIS 3.11 的引导程序和插件为 x86，嵌入的文件检查程序为 x64。Python 的精简标准库逐个成员核对上游字节，验证两个适配器和经审核的 acefile 修改。ZPAQ 源码 ZIP 的每个成员也按原文件校验。未执行第三方 SFX 模板或更改其编译选项。

常规 x64 引擎优先顺序为程序同目录的 `runtime/nanazip/NanaZip.Universal.Console.exe`、`runtime/7zip/7z.exe`，再到现有的系统 7-Zip 后备路径。受机器策略限制时只使用经过固定摘要校验的同一套 NanaZip。SFX 模板只从同一 runtime 根目录取得。由打包脚本编译的分发版只查找程序旁的捆绑运行时，不包含源码目录回退逻辑。普通开发构建仍可在缺少相邻目录时查找源码运行时。`dist` 下的正式构建不得借用源码目录补齐缺失引擎。

许可脚本按锁定图筛选当前 x64 的普通和构建依赖，核验 Cargo 压缩包与来源文件。可用 `python -X utf8 scripts/native_notices.py` 离线复查。另核对安装包内的两份摘要清单、依赖声明、合并许可索引和逐段原文，拒绝重复成员、未索引文本、摘要错误或多余文件。补充许可来源和需要审阅的差异见源码的 `docs/native/notices.md`。

`scripts/native-licenses.sha256` 固定 7-Zip、NanaZip、CPython、acefile、Unicode 和 ZPAQ 的九份独立文本及来源文件。另从修改版 lzma-rust2 源码逐字节比对四份文件，从 NSIS 发行 ZIP 核对 `COPYING`。结果写入 `build.json` 的 `extra_notices`。合并索引的阅读说明、依赖清单和附加来源须完全匹配。运行时目录中随上游分发的文本按各自来源分别核对，保留原始换行。

从 0.20.0 起，便携版内的 `README.md` 和 `CONTRIBUTING.md` 分别从 `docs/native/portable.md` 和 `docs/native/package-guide.md` 按发行版本生成，引用包内存在的相对文件。模板、MIT 许可、安全反馈、恢复和深度解压说明均纳入构建输入核对。打包结束后再次对照输入摘要。项目完整源码树内的贡献说明继续单独维护。

## 项目源码与校验文件

[源码导出工具](../../scripts/native_source.py)单独使用 Git 提交和已核对的构建清单。它读取清单中的 `start_commit`，核对这个版本的 Git 对象、所有文件的路径与内容及清单中的组包输入，不把当前工作目录的其他内容带进 ZIP。导出与解包重编是两个独立的检查，交付时仍要同时保留带有上游源码和来源说明的 `-engine-sources.zip`。

使用事先保存的 `build.json` 摘要作为 `$pin`，把清单文件路径赋给 `$build`。默认在清单所在目录新增源码 ZIP 和同名 `.sha256`，已存在时停止。也可以用 `--directory` 指向另一个已创建的空目录。下列命令分别用于首次生成、使用独立保存的 `$sourcePin` 只读复核，以及测试导出逻辑。

~~~powershell
python -B -X utf8 scripts/native_source.py --build $build --pin $pin --create
python -B -X utf8 scripts/native_source.py --build $build --pin $pin --verify $sourcePin
python -B -X utf8 scripts/test-native-source.py
~~~

首次生成后请把输出的 `sha256` 记录到受信任的位置。核验已有交付物时直接用第二条命令。对早期本地包，可用较新的导出脚本对照旧提交。Git 需要保留对应的提交对象。在本机离线复导出第 23 轮与第 25 轮，源码 ZIP 分别与各自的原始文件相同。此项只说明源码包一致，不保证另一台机器重编的 EXE 具有相同摘要。

### 独立重建便携包

只对可信源码执行这一步，构建会运行项目和依赖的构建脚本。从干净的工作树重新构建，不复用旧二进制。将生成的构建清单和原始便携 ZIP 放在同一目录。先准备匹配的离线依赖缓存及已核对的 NSIS。将可信源码 ZIP 的路径赋给 `$sourceZip`，已核对的 NSIS 目录赋给 `$nsisDirectory`，回执目录赋给 `$out`。沿用上文的 `$sourcePin`、`$build` 和 `$pin`。回执目录应尚未创建，其父目录须已存在且可写。

```powershell
python -B -X utf8 scripts/rebuild-native-source.py --source $sourceZip --source-sha256 $sourcePin --build $build --pin $pin --nsis $nsisDirectory --out $out --require-identical
if ($LASTEXITCODE) { throw "独立重建未通过" }
```

`--require-identical` 要求三个可执行文件和整个便携 ZIP 的 SHA-256 都相同。省略该参数可比较旧构建，摘要差异仍写入 `receipt.json`。`complete` 表示检查执行完毕，逐字节一致需要同时核对 `images_identical` 和 `portable_identical`。各 PE 节的长度、地址和摘要可用于定位差异。该检查不重建安装器，也不能说明其他编译器版本或机器一定产生相同文件。

## 安装、更新与卸载保护

NSIS 将文件放进自己的临时目录。在目标目录执行文件操作的是仅供安装器和卸载器内部使用的 `qing-deploy.exe`。它不会复制到便携版或最终程序目录。用户界面及原有的关联、快捷方式操作仍由 NSIS 和应用处理。

构建时先经 NSIS `/SAFEPPO` 展开原生版本的宏，核对当前用户权限、64 位登记视图、临时目录和外部程序命令。`build.json` 的 `nsis.deployment_helper.nsis_actions` 列出三项文件检查程序操作与十五项应用集成调用。原生安装和卸载使用 `qing-zip.exe --register-open-menu` 和 `--unregister-open-menu`，不调用旧的 `obz.exe shell-enable`，也不在脚本中直接改写菜单。应用处理命令时需自行核对所有权。展开命令核对无法证明登记操作在目标系统上成功。

[NSIS 的 CreateShortCut](https://nsis.sourceforge.io/Docs/Chapter4.html#createshortcut) 会把 `$OUTDIR` 作为快捷方式的起始位置。原生安装器在辅助程序成功提交文件后，检查主程序和卸载程序是否仍存在，再将工作目录换到 `$INSTDIR`。三个快捷方式模板仍在临时目录中生成，创建失败就跳过相应的安装命令。打包检查拒绝在此阶段再解包文件，也会拦截卸载过程中绕过辅助程序返回码 2 的脚本改动。可选入口未能启用时，交互式安装会集中列出项目，卸载时提示对应日志。静默模式不需要响应这些消息。

从 64d6611 起，新构建的原生安装程序区分程序文件与可选的快捷方式和系统菜单。文件部署成功、存在未完成项时，完成页显示“已安装，部分入口未启用”，设置退出码 3 并列出未完成项。不要据此删除或回滚刚安装的文件。从 3435409 起，文件移除成功但部分快捷方式或系统入口清理失败时，卸载也会返回 3。请核对卸载日志，勿把该返回码解读为文件移除失败。此处记录脚本意图，交互式流程和静默实际退出码仍须用获准的可丢弃环境实测。

- 0.18.0 升级时执行 `--upgrade-native-quick-menu`，仅修正明确属于当前程序且缺少保留偏好的完整旧菜单。新配置保留原包，已保存的选择维持不变。归属不确定、缺少条目和其他程序的菜单不接管。部署演练、参数复核与真实登记的区别见[升级演练](upgrade-rehearsal.md)。
- 文件与目录的压缩入口使用 --install-compression-menus，一键解压入口使用 --install-quick-menu。受保护的旧偏好、归属不明的菜单和其他副本留给用户在应用设置中处理。
- --install-native-shortcut 和 --uninstall-native-shortcuts 根据当前程序和既有记录核实归属。同名且身份不明的快捷方式不应被替换。原来的 Tauri 安装器继续使用它原有的命令。
- 打包脚本会校验实际预处理结果和清单。具体保护范围见[格式图标与集成归属](format-associations.md)。

1. 核对当前用户的安装路径、卸载命令、版本和已登记字段。安装路径和包内成员会先按 [Windows 命名约定](https://learn.microsoft.com/en-us/windows/win32/fileio/naming-a-file) 排除保留设备名及带扩展名的同类名称。首次安装要求空目录，名称为 `qing-zip` 的目录可保留既有的非冲突资料。未登记的便携版即使文件内容相同也不能被接管。不允许降级。
2. 已安装的 0.18.0 x64 通过 `scripts/native-deploy/legacy-0.18.0.sha256` 逐项比对。只支持已核对的旧版发行物。遇到未核对的旧版本或发行渠道时，保留原安装并提示用户。原生版后续升级使用 `HKCU\Software\qing-zip\Installer` 下的 `NativePackageFiles` 清单，只接受当前或经审核的历史文件名。清单供判断本机文件归属，不能用于证明发布者身份。
3. 用户词典、个人配置、归档和其他非清单文件保持原样。同名文件内容有变会阻止覆盖。允许补回缺失文件。旧版 `qing_zip_app.dll` 与三张旧版截图只有在摘要相符时才会移除。发现额外的 DLL、可能加载的引擎扩展或 Python 模块会提示先移走或使用独立便携版。
4. 新文件先写入目标目录下独占创建的 `.qing-zip.pending\new`。需更换的旧文件暂存到同卷 `previous`，主程序最后切换。按已校验的句柄执行[不覆盖已有目标的改名](https://learn.microsoft.com/en-us/windows/win32/api/winbase/ns-winbase-file_rename_info)，清理时用[同一文件句柄指定删除](https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-setfileinformationbyhandle)。遇到无法核对的链接、额外数据流或目录重定向会停止。文件或必需登记值更新失败会反向尝试恢复。中途断电、其他进程占用或出现同名文件可能使恢复无法完成。下次发现暂存目录时会停止并提示先保留和核对备份。
5. 安装或卸载登记字段在全部写入后会再次整体回读。若发现差异，按逆序恢复本次写入的字段，保留期间被其他程序改变的内容并提示检查。只有原生版本 `0.19.0-dev.1` 及以后生成的安装记录可以作为原生清单使用。
6. 卸载前复核安装版本和当前文件，并在清理系统入口之前尝试打开各个待移除文件，检查删除访问权限及只读属性。预检不会锁住文件，实际移除时还需重新确认。程序组件有变化时跳过需要运行该程序的系统集成操作。仅移除已核对的文件与程序登记字段，保留修改过的文件及其他内容。若文件被占用，应关闭有关程序后重试。快捷方式、关联等可选操作可能单独失败，卸载日志会记录相应提示。它们不属于程序文件及安装登记回退的范围。

0.18.0 的原始安装包 SHA-256 为 `68632ad3ee7c42661c5da317454b82a9a9ed09031049358f9b186da01b58da31`，便携 ZIP 为 `e6d55f047ec85f04ecad13f70096c6efdca5aeabc6af104212f83519cbae6d2a`。`--legacy-dist` 会校验这两个文件和各自的摘要文件，离线解包并核对 61 个便携版文件及旧卸载程序。旧卸载程序只从安装包中读取。

## 测试与边界

下列脚本可以独立运行。在当前受控工作主机上只验证普通临时数据。带 `--legacy` 的测试只读取旧版 PE，验证打包时会拒绝旧启动器。NSIS 测试采用纯文本占位负载，并明确使用已生成的原生图标。

```powershell
python -X utf8 scripts/verify-runtime.py
python -X utf8 scripts/test-runtime-inventory.py
python -X utf8 scripts/test-slim-resources.py
python -B -X utf8 scripts/test-native-gpui.py -v
python -B -X utf8 scripts/test-native-wrap.py -v
python -B -X utf8 scripts/test-native-provenance.py -v
cargo test --manifest-path scripts/native-deploy/Cargo.toml --offline --locked
cargo clippy --manifest-path scripts/native-deploy/Cargo.toml --offline --locked --all-targets -- -D warnings
$icon = (Get-ChildItem native\target\hardened\x86_64-pc-windows-msvc\release\build\qing-zip-*\out\qing-zip.ico -File | Where-Object { Test-Path -LiteralPath "$($_.DirectoryName)/assets/icons" } | Sort-Object LastWriteTime -Descending | Select-Object -First 1).FullName
python -X utf8 scripts/test-native-release.py --legacy evidence\baseline\release --legacy-dist .\dist\0.18.0-x64 --source-cache .\tools --nsis .\tools\nsis-3.11 --icon $icon -v
```

打包过程中会在独立临时目录解开实际便携 ZIP，并运行其中的 CLI 与工作进程，验证 ZIP 和 7z 的创建、列表、完整性、逐字节解压、目标冲突、截断输入和原件保护。普通主机检查明确跳过独占文件、更新助手与相关重试测试。保留原始完整验收脚本供获准的可丢弃环境使用。

### 2026-12-29 本地验证

在 Windows x64 上，接入设备补丁后重新通过 19 项打包测试、5 项 GPUI 来源测试、6 项构建回执测试、11 项安装辅助程序内存测试和 4 项临时目录测试。安装辅助程序另通过 `cargo fmt --check` 和 Clippy 警告即错误检查。表中同时保留之前的 NSIS、纯内存测试和 5 项共享资源回归记录。回执位于 `evidence/baseline/release-tests/`。

首次试验期间源码发生改动，脚本按预期中止并拒绝建立可复用回执。稳定源码后依次完成 `--build-only` 和 `--package-only`。当时 HEAD 为 `48704038`，存在协作中的未提交改动。用于核验流程的本地包 `checked-gpui-d3d` 只对应 `gpui-build-02.json` 所记载的 608 份本地构建输入及该轮上游副本，不代表最终批准的发布版本。核对便携目录 61 份文件、安装包离线解包结果、504 个 Rust 依赖版本、944 份 Rust 授权索引条目以及 14 份其他授权和来源文件。ZIP 与 7z 普通数据复核通过。

| 文件 | SHA-256 |
|---|---|
| `native-nsis-03.log` | `c06f05f8f9f608bb5d2d311b3a00839907d8c7f323f67eee95266082124a0aca` |
| `nsis-archive-check-01.json` | `0e374c311a41c6dd0a4a12872aacdd9430b545164bb5a47c7362e90455be8e79` |
| `guard-03.log` | `4edad02d669d412efe876959513801ece8945bada08bd306b48cb70cb8795231` |
| `slim-resources-01.log` | `2e95e3d940757fb6dce51dc4cbb15f2e54f396ba9c6886c84f41fd603321a657` |
| `gpui-compile-02.log` | `9255fab76841ebe5d94a5ad4ca86cd6308e9f0fa9bf42462abaee22e26d89657` |
| `gpui-package-02.log` | `567a2e22a766d4b0efe22cbddc9d3ad6bb124e16a29b17de4b538b3def335dd7` |
| `gpui-receipt-02.json` | `7762f8326370cc5c6297fcc0fc19829770ffb7dd13459fdfab429f0c6e38ca06` |
| `gpui-build-02.json` | `04559e4b1089bf465107294bb25498403893fc0a1e6e2daece3387e938f1ccb7` |
| `gpui-source-03.log` | `ed67b2d673fd5931e335c1a74b0b78d525acc1e9b00da33b3f9c682b82542819` |
| `gpui-provenance-03.log` | `009bb6348259625c08f27a9888342fc117aa1b093ab490d573d5bbf38836d23f` |
| `gpui-packaging-03.log` | `29c39689d89afa3e5d94905f67ee77e065a194d111afe09b2ea02ee2a1ce42b9` |
| `gpui-deploy-04.log` | `d339931c942d06eaabcfcf7252f6c86eb9b580ab5ef6dde23c2e8acda2d5be05` |
| `gpui-combined-01.log` | `2cabec68a90143a9c47bbb08318128dc0138b02003a494bcd232ee9901c92e98` |

最后一份记录来自后续的双补丁准备工作。6 项来源测试、6 项构建回执测试和 504 个依赖版本核验通过。上述 `gpui-build-02.json` 只对应 Direct3D 单补丁，不能作为双补丁打包或实窗验收结果。

### ab6 与后续双补丁的归属

[ab6 实窗对照](ab6-interaction.md)使用干净提交 `bd54fa56a61f157d09814f3eaac936e631f0ad46` 直接生成的 x64 Release。离线复核从该提交读取 Git 对象，按 Windows 路径顺序重算 609 个编译输入，摘要为 `cd299abd5f688d84176cc1a2f22682e1c931bb76fa73da535be112e16aa79ae6`。另核对 30 个打包输入、版本 1 编译回执 `bd6212420412e6f1d4fff301c2c3624781802ea9a287e8625feffbe57cc30e02` 和三个程序。便携目录和压缩包内的 61 个文件逐项相符，引擎源码包 106 项 CRC 通过。离线检查没有运行安装器或重做安装包解包。

| ab6 文件 | SHA-256 |
| --- | --- |
| `qing-zip-0.19.0-dev.1-portable.zip` | `0c6cdb2478b8abda0edf75e21d84db7d49c792cc498985ca945976f1bd25c600` |
| `qing-zip-0.19.0-dev.1-setup.exe` | `c65d1570bf04ef7d98837a5a4c35a1f4256c60592db915cb65bd804a239d7f07` |
| `qing-zip-0.19.0-dev.1-engine-sources.zip` | `9b574e5ffa74ca64b3fe20c5d857e81a6fc70b154df19ab2da68c73191a3e6e5` |

两个 GPUI 0.2.2 副本都已逐项核对 183 个文件。ab6 只带 Direct3D 修改，源码树摘要为 `97376749bb00e8c5d23bdd8587d8cb55f47228ef5b393b55051dad3f3d67645d`。加入 Windows 拖放修改后的树摘要为 `0da66934a5e76a1cd82e884786537f6f48fc6b35be5971772a87be5a2c35ddee`。ab7 的版本 2 编译回执已独立重放，实窗行为另行验证。复跑来源、编译回执和离线核验器测试分别通过 6、6、2 项，包含先报失败再报成功的异常 Cargo 输出。

以下命令依赖保留的本地构建目录、编译回执、对应的 GPUI 副本和 Git 历史。第二个参数使用已记录的 `build.json` 摘要。核验器仅适用于干净提交且打包布局与源码目录规则仍匹配的版本，不会切换工作区或执行包内程序。

```powershell
python -B scripts/audit-native-build.py dist/ab-workbench-6/build.json 1f8762cde87b33fe51102cc218b1f4d21e7bb0cdeb95224ee6f9302109d4026c
python -B scripts/test-audit-native-build.py
```

### 安装与卸载图标

回查 ab6 时发现，主程序的资源组包含 qing-zip 的 12 档 PNG，安装器和卸载器实际使用的都是 NSIS 默认图标，各有 7 幅位图，只有 16、32、48 三种尺寸。原有的 PNG 字节搜索无法确定 Windows 使用哪组资源。原包按基线保留，不能通过新增的图标检查。

`835a2c3` 在原生分支为 MUI2 指定 `MUI_ICON` 和 `MUI_UNICON`，避免向导宏使用默认资源。打包时从 GUI、安装器、离线拆出的卸载器各读取唯一的 `RT_GROUP_ICON`，按资源 ID 查找 `RT_ICON`。即使 NSIS 与主程序为图片分配的 ID 顺序相反，16、20、24、28、32、36、40、48、64、96、128、256 像素的图像也须逐档与同一份 ICO 完全一致。另核对便携图标与 128 像素项一致。新回执在 `nsis.icon_png_sha256` 记录每档摘要。

2026-12-29 使用已核验的 NSIS 3.11，在独立临时目录完成 20 项发行测试。另组装一份仅含 ab6 主程序、128 像素图和 59 个文本占位文件的测试负载。通过离线解包复核 17 个安装与卸载动作的脚本展开、文件列表和内嵌资源，并以独立 PE 读取器复核两个引导程序各 12 档的逐字节结果。新增检查能拒绝原 ab6 安装器。本次未运行 Setup 或 Uninstall，实际安装效果、资源管理器图标缓存和跨 DPI 显示仍待验收。

| `evidence/baseline/release-tests/` | SHA-256 |
| --- | --- |
| `nsis-icons-01.log` | `a4603f22097e069dbb671035c40f91c07935b174312f181ee305076c3752df48` |
| `nsis-icon-audit-01.json` | `4a867e679301a4416b4f8b547ec7c022d1baa7787b1f3e7613190559fdf34e78` |

对包含新回执的完整候选包，给 `audit-native-build.py` 加上 `--icons`。它会用已核验的项目 7-Zip 在独立临时目录拆出卸载器，再核对三组图像，不执行安装操作。

### ab7 完整发行候选包的离线复核

2026-12-29 对应源码为 `0abe48ac5ac6a8423f94f70155e66a6736da86f6`。重放版本 2 编译回执 `584e1719b802e200d76d8b94a1a687a77f5e673ec3fc78b7f2fcde0a76d7b3c7`，确认工作区干净且未复用预编译的应用程序。GPUI 的树摘要与上述双补丁版本一致。核对范围含 627 个源码文件、32 项组包输入、61 个便携文件和 106 个引擎源码包条目。

```powershell
python -B scripts/audit-native-build.py dist/ab-workbench-7/build.json 9e60a7d5ad6f18a8de5e6e7de75eeaf9b9f55289b63fa4da4ea844e882a8443b --icons
```

另用 pefile 2024.8.26 逐一读取 x64 主程序的图标组 1、NSIS x86 安装及卸载引导程序的组 103。三组语言 ID 均为 1033。Pillow 12.2.0 校验并解码 36 幅 RGBA PNG，每幅均含透明和不透明像素。各档摘要与发行回执一致，便携图标也与 128 像素档相同。按原始尺寸目检，16 像素能辨认白色 Q，32 像素能分辨文件夹页签和拉链。该检查不覆盖 Windows 实际选图、图标缓存或缩放。独立回执 `evidence/baseline/release-tests/nsis-icons-ab7-01.json` 的 SHA-256 为 `8048bc2b2539142d0a3bc50c7328b803f7666e18ce6854b5079ab6d7a773e8c0`。未运行安装或卸载程序。

### 运行边界

`simulation.rs` 的四组测试仅对自建临时目录中的普通文件执行生产代码的内容检查、复制、移动、清理与回滚。模拟程序、运行时和卸载器全是文本。两份原生版本记录由测试构造，安装信息始终保存在内存。核对范围包括以下行为。

- 中文含空格路径下的首次放置、版本替换、退役文件移除、清理和再次放置，保留词典、便携配置和用户笔记。
- 在升级及移除阶段模拟第二次安装信息写入失败，检查旧文件摘要、保留的退役文件与全部内存字段恢复。
- 暂存时拒绝损坏的负载，保留先前的工作区。修复缺失文件，遇到额外组件和个人修改时拒绝覆盖，移除其他已核实内容后保留这些文件并返回提示。

测试没有执行安装、卸载或系统集成入口，不访问真实注册表。实际安装、快捷方式、真实 0.18.0 升级、占用、取消、权限不足、中断恢复、关联清理和特殊文件系统边界仍须在获准的可丢弃环境中复核。签名、GUI 与真实性能另行验收。

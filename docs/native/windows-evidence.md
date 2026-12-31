# Windows 工作台回执索引

本页给[迁移清单](parity.md)标注可独立核验的执行范围。2026-12-29 在 Windows x64 的未激活私有桌面上，原生界面使用临时配置与普通测试数据，窗口报告 144 DPI、160 Hz。两批各有 39 个场景、44 次原生主进程启动、3 次明确记录的二次投递进程退出、1 次迁移源程序启动、185 张 PNG。两批重复执行同一批场景。调试批使用两个版本，ab4 为统一打包的 0.19.0-dev.1 开发候选。全部 88 次原生主进程均正常退出，退出宽限期后所属 Job 没有残留成员。主进程启动数不含“打开已创建包”时附属的工作台子进程。

## 程序与回执

| 程序 | qing-zip.exe SHA-256 |
| --- | --- |
| Debug A | ecad8dee138e8c80ea1fa100cafc72687d406d2d364800100905d780a3a0fdab |
| Debug B | 11c3443e36fc66e4026bd88f3e459a6151471ddc8b15e2fa0753f1a3be2c98be |
| Release ab4 | cb1367223e0a34fa23b406293117dbd3377c2fefa6ff6cd6da1a92661abe7b22 |

迁移源程序是 [0.18.0 x64 基线](baseline.md)的隔离副本，SHA-256 为 `d612aa48da5475686456d88b0f7413105e9864f73a08835574e7afffff2e300d`。只有为旧版生成测试配置时启用自身 WebView 的观测。ab4 的 `dist/ab-workbench-4/build.json` SHA-256 为 `740cc39449003a7f7cf0ff6737fc05707329ced654edac79bc945a68876f63cd`，已在本机比对便携目录的程序和运行时摘要。Debug 版本以执行时记录的主程序摘要分组。

| evidence 下的目录 | 程序 | 场景 | 原生启动 | PNG | JSON SHA-256 |
| --- | --- | ---: | ---: | ---: | --- |
| workbench/check-006 | Debug A | 7 | 8 | 19 | 99080e1517c52f8ed16bc16e7e623dc571d8f747138867253a30d2e6652c78f1 |
| workbench/windows-004 | Debug B | 4 | 5 | 11 | d7a694768a3a7a4304b47d404fe13f694e00b72ddb0138307daf280a69caf98d |
| workbench/create-003 | Debug B | 1 | 1 | 6 | 503c0f4055d657e7cd496d4e17a999a58d090f2ca01c4cdb9acb6a1a13600cf8 |
| workbench/add-001 | Debug A | 3 | 3 | 8 | 695672ec4b7c43e31209a905d62dcb86072a0db4da46f32aa8760b79d1a149ba |
| workbench/retry-001 | Debug A | 1 | 2 | 2 | c6243b81c32c3255f78991cd266f34623d2ea4505e2fadc196200324a636f09f |
| workbench/upgrade-004 | Debug A | 1 | 2 | 5 | 0dfd6fd3447230fee19310f755660fbfd786e8ccdf4c348d7777f0a1007600ed |
| desktop/sessions-04 | Debug A | 12 | 13 | 29 | 0934aa71433b9f2fcfe7adef129274b49fe3871e28026fdb3b689b26e1cd06a1 |
| browser-model/browser-3 | Debug B | 7 | 7 | 69 | 5c33e43f61b4f8ef65f362d091a6a7b8ab9c7ad3fb0f00a82a0a446913cbebf2 |
| browser-model/debug-f6-5 | Debug B | 3 | 3 | 36 | 6370df415a4314b0d0023a4f56dc652ed0cd119a03170ea2d2eec3943da26eba |
| workbench/ab4-workbench | Release ab4 | 7 | 8 | 19 | b6ca3758c0b8c35ff7c9ed165d27f977894177801a59ac233950fd73bb94bc3c |
| workbench/ab4-hash-workbench_windows | Release ab4 | 4 | 5 | 11 | bc6e25866a10210f1172a3b376427cb9c2cb12295a404c7bbc3224834f25142a |
| workbench/ab4-workbench_create | Release ab4 | 1 | 1 | 6 | 1d50876f5dec67ef7cc5c5f067788358b3e6e87368346fd0893ff5b2980c85dd |
| workbench/ab4-workbench_add | Release ab4 | 3 | 3 | 8 | 654f59ae2709e3603ff151e4d8b06fc5c874917049192e8e8d68d8a407db37de |
| workbench/ab4-workbench_retry | Release ab4 | 1 | 2 | 2 | ae34f16c834f9f827478151213983c41249533086a9ba9b329e32a8d88a04e2c |
| workbench/ab4-hash-workbench_upgrade | Release ab4 | 1 | 2 | 5 | 3df6afdcb57b31a4be3360d4a90383cec0cf08483230c766074ecbaa6a2c98c8 |
| workbench/ab4-workbench_sessions | Release ab4 | 12 | 13 | 29 | af43bed56f4f648aab6b9721f6cab7bd7fff3829007fe2432761543fadcd7b9b |
| browser-model/browser-4 | Release ab4 | 2 | 2 | 24 | bcc66068d3b6a055437797fce9a3ba25e01c1ba1984d2973c9af3e5461f07ef4 |
| browser-model/browser-4-rest | Release ab4 | 5 | 5 | 45 | 578761f6195c869b55816ae1adce7d81a55a90e304278f87883d9424a1279e10 |
| browser-model/release-ab4-f6 | Release ab4 | 3 | 3 | 36 | 0d7f31a2936f7497001029e8d338509096cfa522753b43b3ebc6b60160aea0b8 |

F6 两行读取 `receipt.json`，其他行读取 `workbench.json`。两张早期辅助窗口图由脚本单独保存，未随原回执索引，以下为事后核对的 SHA-256。

- `workbench/windows-004/tool_lifetime/02-editor.png` 为 `a5b92bcda1ef25fe600d87c133a9247adb1daa105cbab1d616025f8aeaadab00`。
- `workbench/upgrade-004/migration/01-original.png` 为 `b555261c26af33d1fa13b836b57a75232591c33d3cfbbf231b6d9d630b3e5941`。

`e784ddd` 补齐这两处回执，ab4 用 `ab4-hash-` 两组重跑替代早期同场景，两次均未重复计数。调试批直接索引 183 张，ab4 直接索引全部 185 张。

## 复核方式

在重构目录运行 `python -X utf8 scripts/native-bench/audit_workbench.py --index docs/native/windows-evidence.md --pixels`。脚本仅离线读取回执和截图，核对表内的程序与回执摘要、场景状态、启动和退出、独立桌面、图片集合及逐张摘要。`--pixels` 还会解码图像，拒绝空白截图。新增样本可将参数换成 `workbench/新目录` 先检查并打印一行摘要，审核通过后把主程序 SHA-256 映射到新版本再加入表中。缺少本地忽略的 evidence 目录时，需要取回对应测试构件。

这些核查无法重建已清理的临时文件。下述产出和原件结论来自每个脚本执行时的断言。通过摘要与非空检查也不能证明每个控件都正确、所有页面都美观、窗口实际呈现到物理显示器，或运行环境没有干扰。

## 逐组核对

脚本均位于 `scripts/native-bench/`。所有密码场景只用测试归档创建时指定的值。

| 脚本 | 运行时的主要断言 | 未覆盖的边界 |
| --- | --- | --- |
| workbench.py，7 例 | `browse` 预览中文文本与 PNG，退回后提取整包 5 项，检查名称、字节、原包和解压面板焦点。`create` 与 `grouped` 对两个输入和文件加目录分包，确认前无产出，再用独立 ZIP 读取核验成员、CRC 与字节。`known` 检查加密标记，以已知密码实际取回内容，检查设置中无该明文。`rewrite` 改名后先取消删除再删除选中项。`nested` 打开并关闭子包。`quick` 递归提取两层 ZIP 并保留原包。 | 点击完整性检查后仅等待拍图，不能证明检查完毕。快捷样本只校验叶名和内容，未充分核实所有相对目录。 |
| workbench_windows.py，4 例 | `file_launch` 两次二次投递，相对路径、重复项、缺失提示及已有标签激活。`partial` 创建选择含可用与缺失文件，取消无输出，确认后只收入可用项。`open_created` 打开新包后关闭独立工作台，核对创建窗仍存活。`tool_lifetime` 设置中打开编辑器选择子窗，关闭所有者后子窗仍存活，最后一窗正常退出。 | 未调用系统编辑器，也未实测 Explorer 投递。 |
| workbench_create.py，1 例 | `interrupted` 三份输出中临时移走第二个来源，核对仅首项成功。恢复来源后重试另两项，逐份核实内容、CRC 与来源。首项字节与修改时间未变化。 | 来源缺失可恢复错误，未模拟系统崩溃或磁盘故障。 |
| workbench_add.py，3 例 | `failed_retry` 检查重名提示、移走来源后保留草稿与原件，恢复后重试。`sync_review` 未确认和确认后来源变化均阻止写入，重审后只删除目标范围内的旧条目。`protected_add` 仅新成员带加密标记，旧成员仍可读，设置无明文。 | 新增成员只核对加密标记，未独立解密，未覆盖原包已经混合加密的情况。 |
| workbench_retry.py，1 例 | `edited_destination` 取消已知密码输入，在任务详情换目标，再次取消后重试，核实目标保留，输出仅位于新目标，原包不变。 | 未覆盖全部失败原因和并发重试。 |
| workbench_upgrade.py，1 例 | `migration` 用隔离旧版实际生成深色与跳过偏好。新版本先从快捷入口使用旧偏好，显式重试跳过项，确认旧数据与原件未变，再核对首次常规启动建立原生偏好。[升级细节](upgrade.md)另列旧配置边界。 | 没有安装、卸载或接触真实个人资料。 |
| workbench_sessions.py，12 例 | [逐场景结果](sessions.md)包含三层编辑、祖先冲突、退出中投递、双栏持有、已知密码取消、坏内包、改名冲突、切标签同坐标单击及受控外部编辑交接。 | 测试编辑器仅操作临时副本，未验证其他安装程序。 |
| browser.py，7 例 | [B01–B09](browser.md)覆盖目录与树、十万项视口、列调整、选区、三包与十标签、非 UTF-8 标志的 GBK 名称和属性。ab4 将 2 例和另外 5 例分开记录。 | 各代码页的完整读写、外部竞争和系统拖出未在此组实测。 |
| files.py，3 例 | [L01、L02](browser.md)的 F6 双栏，121 项与十万项都验证 PageUp 14 行与 PageDown，另有重复叶名称定位。核对导出、同名保护及新建目录结果。 | 调试轮曾因缺少相邻运行时报错，修复部署后重新执行，未放宽加载条件。无真实移动、流、事务或链接操作。 |

### 补充后端验证

以下为本地 CLI 结果，不代表 GPUI 的选择、提示、恢复向导或原件交接已经验证。

- `scripts/check-zip-recovery.py` 的 `evidence/ab4-zip-recovery.json` SHA-256 为 `93f6b4751716fa475913efc54af76e69dcbfc5c499211a86f14996418eafa9b2`。回执内 `obz.exe` 的 `f75cf0a6971e6fbdf9678e5c35bc8dbebebb77e33f40791f143f3e6ca770c305` 与 ab4 打包清单一致。71 项含代码页、同名编号保留、按序号选择、选区外 CRC 故障、只提取已验证项和拒绝覆盖。附加 208 个单一名称中 206 个自动识别正确。短名称 `付款.txt` 与 `영수증.txt` 自动检测有误，分别显式使用 936 与 949 后列名和提取内容正确，归档字节不变。关联 B08、E04、M05。
- `scripts/check-rar-recovery.py` 的 `evidence/ab4-rar-recovery.json` SHA-256 为 `ce49e0d5493f2840f76c7e03c9da19b0dfd31dbebfcfd25736524c2c961ec5cc`。28 项中 12 个缺卷和 1 个数据损坏样本由 REV 恢复，另有 4 个 RR 恢复。恢复信息不足、目标已经存在、损坏或重复恢复卷等 11 例按预期拒绝。28 条记录均核实来源未变。旧回执只含场景，无法仅凭 JSON 独立确认程序摘要。错误诊断含本机临时目录，仅本地保存，分享前需脱敏。关联 M06。

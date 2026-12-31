# 0.20.0 第二十轮实窗与升级复核

在 Windows x64 从 `06b1d02089c0cf3d7e4c5ac949f5e6f9a0102492` 干净构建。构建开始于 2026-12-30 22:20:59，结束于 2026-12-30 22:22:20（UTC+8）。本机目录 `dist/ab-workbench-20` 中的文件均有同名 .sha256。未签名、未发布。

| 文件 | 字节 | SHA-256 |
| --- | ---: | --- |
| qing-zip-0.20.0-portable.zip | 29,217,924 | `bfa46c7969a8e50612f0d04287cfe006a1bc81e7b583fac890e492d0df45fb07` |
| qing-zip-0.20.0-setup.exe | 18,562,120 | `099437a527a0852d0ddd1aa189468008fdd7e637ce7bb3c43d0d7fddb0e6e2b4` |
| qing-zip-0.20.0-engine-sources.zip | 20,667,204 | `9b574e5ffa74ca64b3fe20c5d857e81a6fc70b154df19ab2da68c73191a3e6e5` |
| qing-zip-0.20.0-source.zip | 30,407,317 | `a56e862f166ef49ee5c520f1cf636dfa3be1248a6e532a2361218d789131b0f0` |

构建清单 SHA-256 为 `3c7a00592d4a59458dcfe2487f5962adeeb08de11cc5cd2981e4bd1d413bdef6`。主程序为 `000a34acc679272a9b8e941b4641f421a74127a8b9a8bd46487bdbdfd4d00c21`，编译回执为 `563c68652bcc7e32ebb229a826da9f534d2c7f657d81a2ababfa6cc2ad868690`。核对 754 个编译来源、43 个组包输入、66 个便携文件及 106 份引擎来源。项目源码 ZIP 含 2,784 份文件共 64,844,931 字节，与 Git 对象及提交号一致。独立交叉复核包括 183 个 GPUI 源树文件、4 份平台补丁、944 份 Rust 授权和声明及 14 份其他声明。主程序、安装和卸载图标均核至 16–256 像素共 12 档，另有 ZIP、7z、RAR、TAR 和通用归档图标共 60 幅。

## 实窗回归

2026-12-30 22:22:25 至 2026-12-30 22:51:01（UTC+8）。使用[本提交的独立配置、场景及原始回执检查](release-matrix.md)。首轮失败保留在索引里。以下启动与截图只计算已整组通过并复核的回执。窗口报告 144 DPI、160 Hz。所有脚本沿用默认输入节奏，没有根据 DWM 等待值追加延时。这里不据此推算帧时间。

| 核对项 | 结果 |
| --- | --- |
| 首轮 | 151 组，587/588 |
| 整组核验 | 579 项，707 次主程序启动，12 次辅助启动，1 次旧版启动 |
| 本机离线索引 | 2,739 处文件链接，2,310 个不同目标，2,155 张不同截图 |
| LF 归一化清单 | `361128125f6fbd8db01a15433ba130df217be19d8c04b1b1abd9e112e864f145` |
| `evidence/ab20-matrix01/summary.json` | `68eb4bb0676099fb50d7e7ed7606828254f796be36916938263630be2b7c7b39` |
| `evidence/ab20-matrix01/plan.json` | `802873cbb6aa4cc3bf9ab53b902df2aa8428ce6641ea029bd3b2dd0fc8011a6e` |
| `evidence/ab20-first-only/index.md` | `4a91d8b0d3bc808d4696567b1cd275d5a2e6f7b8891f3dd15f35dda9e5ab21e9` |
| `evidence/ab20-first-only/ledger.json` | `38a5a1dd3a8622ccb549ea58ba7eafa4dda7f1ffef6c292ff4f1940cf9e7f26a` |

## 预览首次失败

`workbench_encodings/japanese` 选择 CP932 并应用后，列表中出现 01-日本語.txt。脚本点击该行，发送空格，未观察到应显示的正文。失败截图保留了已选中行，未显示预览窗口。DwmFlush 三次读数为 2.611、5.812、6.294 ms。仅靠这些记录不能判断按键是否已到达预览命令、应用是否漏处理，或采集过程是否受到了影响。

失败截图 `evidence/ab20-matrix01/workbench_encodings/japanese/failure.png` 的 SHA-256 为 `168a2ed615f04f0ff7f5d449a531101a9ae9608c626b359edbd8c5e47f64c2f3`。保留该组全部 9 项记录，离线索引使用 `--first-only`，整组计数不纳入该组中的其他 8 项。以下整组九项通过，日文预览又单独通过三次。复测使用同一交付目录的程序、同一脚本、同一临时数据生成方式和原始等待条件。回执在 `evidence/workbench/<运行名>-workbench_encodings/workbench.json`，不替换首轮。

| 运行名 | 复测 | 截图 | 回执 SHA-256 |
| --- | ---: | ---: | --- |
| v20-encoding-80a | 9/9 | 30 | `d758f3dc37f36553e8b607f6be8144fab86cb95f2952b8e115a47233d6367a6a` |
| v20-encoding-80b | 1/1 | 3 | `343bb613be7a9d0deed3f7409a6d9913dbfe068dc6ffacc9aaee3ec02f9f2656` |
| v20-encoding-80c | 1/1 | 3 | `d3bd27873ae58b955078227678074ba210c588426ec8ec6d0492f280a7cfdf47` |
| v20-encoding-80d | 1/1 | 3 | `218e13aab1ef9667ecfae29cc076bbf6add6b49daebba2cd41d0cfd9c37d3a8a` |

## 普通范围验收

- M02 的 `updates` 对照添加替换、更新、仅更新及子目录范围，包含时间相同但大小不同的来源。`maintenance_more/deletion_pages` 逐页检查 13 个待删项。`sync_review` 五项分别改变来源文件、原包、所选来源、更新模式和预览版本。`sync_protection` 验证修改写入保护后旧勾选失效。未确认不会提交，取消后原包不变。
- N01 的 `member_suffix` 分开核对无后缀普通项、显式打开和双击复用。`properties_sessions/layers`、`writeback_scope/family`、`nested_reopen` 覆盖各层输入、重开时的版本变化及父链来源。`sessions/bad_inner` 验证失败后的工作副本及会话清理，最近记录只保留外包。
- B09 的 `overlap_properties/overlap` 同一条目显示本地时间 2025-06-11 13:24:22 和原始时间 2025-06-11 05:24:22Z。未知大小及慢查询取消仍需扩展实窗覆盖。
- 深度解压一次只保存部分目录时，`batch_deep/partial_publish` 核对已写出的目录、仍需处理的结果及重新保存后的数据。`tool_descriptions` 验证按旧版说明找到工具。`parent_refresh` 验证内层改名和注释写回后祖先标签更新。

PE 离线检查见 `evidence/ab20-runtime-01/imports.json`，SHA-256 为 `446ed0440fea5f88a81a0c7da4c1258c1c060cdf6bb9c203c4e32cff228c2f9a`。主程序没有 Tauri、WebView2 或 JavaScript 运行时依赖。包中仍保留旧格式组件和原版 7-Zip 自解压模板。


## 升级、回退和再安装

把 0.18.0 和本轮安装介质作为数据，按 [S07 普通文件演练](upgrade-rehearsal.md)操作受管文件。登记状态保存在内存中。35 份沿用、23 份替换、9 份新增、4 份退役。模拟升级失败还原 62 份旧版文件。升级、缺少主程序时的修复、移除失败回退、正常移除、重装各核对 67 份。3 份非受管文件不变。另核对升级 61、安装 78、移除 78，共 217 处模拟中断。未执行真实安装器、卸载器、文件关联或系统登记。

原始证据在本机 `evidence/desktop/ab20-release-01`。脚本与跨机器复测说明保留在源码。下列为该批文件的 SHA-256。

| 名称 | SHA-256 |
| --- | --- |
| cross-check.json | `6f4e0f4563dc6bfcbeeaad3a2fe323de79961e3381b0208422528f916641e948` |
| review.md | `8ab4cec3624b5cccca11a6c1eab4358dd2192403fd5d89ffe16b8c0ff7acee12` |
| hosted-plan/receipt.json | `1ebc3e4f5b91577c6832a8fe45467c447e75342f077865b5add69e214d567f89` |
| upgrade/checks.txt | `5381c60f099ecefc9e72d996c92b2ef2f30bd8e703411a67fd13254e4329cdc2` |
| upgrade/receipt.json | `ff4d526c61166e3ab0171dccb1ece180d6a44e67678f2028cafd70a96f6a24d0` |
| upgrade/test.log | `0c287fdd6d90ac5dc14fc09be06f2fcf3808773fe1e28188549eaa30528ef5c9` |

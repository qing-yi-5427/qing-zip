"""Ordinary ZIP fixtures for code pages, ordinal selections and explicit recovery.

Run against a packaged Windows CLI plus its sibling worker. All file changes
are confined to a disposable directory. No reference decoder is installed.
"""
import argparse
import base64
import hashlib
import json
from pathlib import Path
import struct
import subprocess
import tempfile
import warnings
import zipfile
import zlib


PAGES = {"gbk": 936, "big5": 950, "cp932": 932, "cp949": 949,
         "cp437": 437, "cp866": 866, "utf8": 65001}
NAMES = {
    "gbk": ["资料/财务报告", "家庭相册", "年度总结", "系统配置"],
    "big5": ["年度報告", "計畫與進度", "資料夾/備份檔案", "聯絡資訊"],
    "cp932": ["画像", "デスクトップ", "東京/旅行の写真", "取扱説明書"],
    "cp949": ["사진", "한국어/여행기", "내 문서", "작업 보고서"],
    "cp437": ["résumé", "über", "café", "piñata"],
    "cp866": ["Смета", "Москва/архив", "Снимки", "библиотека"],
    "utf8": ["報表", "🌤️", "こんにちは", "документ"],
}


# Each name is the only entry in a ZIP. No language hint from other entries.
SINGLE_NAMES = {
    "original": {
        "gbk": ("图片|目录|报告|文档|新建文件夹|资料|说明|简历|发票|照片|中文|我的图片|工作资料（终版）|张三|备份|音乐|脚本|数据|压缩包|测试|"
                  "数据表 2025|财务资料/报表|网络配置/演示|测试文档2026/参考"),
        "big5": ("報告|目錄|圖片|使用說明|旅遊相片|資料備份|下載資料/相片|照片|專案"),
        "cp932": ("画像|資料|写真|新しいフォルダー|圧縮ファイル|説明書|日本語|ダウンロード/注文書|東京|テスト用"),
        "cp949": ("새 폴더|문서|한글|사진|보고서|백업/프로젝트|설명서|이미지"),
        "cp437": ("café|résumé|über|años|Español|Büro|élève|Français|schön|crème brûlée"),
        "cp866": ("Документы|Отчёт|Москва|снимок|фото|Загрузки/Проект"),
        "utf8": ("图片|报告|文件|日本語|café|簡體資料|漢語|📷照片|한글|данные"),
    },
    "additional": {
        "gbk": ("计划|预算|病历|付款|明细|档案|开发工具|安装说明|商品清单|快递照片|更新日志|训练数据集|证件照|身份证复印件|会议纪要|家庭账本|"
                  "压测文档|源代码|用户手册|序言|产品|本地化文件"),
        "big5": ("授權|會議記錄|隨身碟|預算|檔案|地圖|報價單|對帳單|設計稿|網路設定|收據|通訊錄|履歷|報表|公告|教學資源|繁體中文|工程圖|影像備份|"
                  "軟體|臺北市|範例"),
        "cp932": ("猫|請求書|写真集|申込書|大阪|名前|大学|価格表|設計図|学校|注文書|研究室|ゲーム|インストール|音声|取説|仕様書|第１話|説明|風景|"
                  "資料集|音楽"),
        "cp949": ("서울|음악|지도|일정|영수증|회사|일기|출근|컴퓨터|가족|발표자료|학교|가이드|게임|주문서|부산|파일|새해|여행|경기도|소개|이름"),
        "cp437": ("Åland|Noël|façade|Göttingen|Köln|Lübeck|jalapeño|caffè|niño|naïve|"
                  "schöne Grüße|Björk|España|Frühling|Málaga|Coöperatie|Hôtel|forêt|déjà vu|"
                  "garçon|Müller"),
        "cp866": ("Банк|музыка|Книга|Март|счёт|Презентация|доставка|море|Альбом|России|Киев|"
                  "сумма|Работа|Письмо|планы|путь|Таблица|облако|руководство|Тест|архив|Файл"),
    },
}


def single_names(exe, root):
    rows = []
    for group, cases in SINGLE_NAMES.items():
        for codec, stems in cases.items():
            for stem in stems.split("|"):
                name = stem + ".txt"
                path = root / "one.zip"
                target = root / f"single-{len(rows)}"
                entry = Legacy(name, codec)
                content = b"known"
                if group == "original":
                    entry.date_time = (2025, 1, 1, 8, 15, 0)
                    content = b"contents\n"
                with zipfile.ZipFile(path, "w") as z:
                    z.writestr(entry, content)
                initial = path.read_bytes()
                listed = run(exe, "list", path)["entries"]
                assert len(listed) == 1
                auto = listed[0]["name"].replace("\\", "/")
                options = []
                if auto != name:
                    options = ["--codepage", str(PAGES[codec])]
                    corrected = run(exe, "list", path, *options)["entries"]
                    assert corrected[0]["name"].replace("\\", "/") == name
                run(exe, "extract", path, target, *options)
                assert outputs(target) == {name: content}
                assert path.read_bytes() == initial
                rows.append(dict(group=group, codec=codec, name=name, auto=auto,
                                 manual=bool(options), sha256=hashlib.sha256(initial).hexdigest()))
    # Two very short names have plausible competing readings. Keep recording
    # actual results even if their rankings improve on a later release.
    unexpected = [r for r in rows if r["manual"] and (r["codec"], r["name"]) not in {
        ("gbk", "付款.txt"), ("cp949", "영수증.txt")}]
    assert not unexpected, unexpected
    print(f"Unmarked ZIP names: {sum(not r['manual'] for r in rows)} auto, "
          f"{len(rows)} extracted including explicit corrections")
    return rows


class Legacy(zipfile.ZipInfo):
    def __init__(self, name, codec):
        super().__init__(name, (2024, 6, 1, 9, 0, 0))
        self.codec = codec

    def _encodeFilenameFlags(self, *args, **kwargs):
        return self.filename.encode(self.codec), 0


def run(exe, *args, ok=True):
    result = subprocess.run([exe, *args], timeout=90, capture_output=True)
    reason = result.stderr.decode("utf-8", "replace")
    assert (result.returncode == 0) == ok, (args, reason[-750:], result.stdout[:250])
    return json.loads(result.stdout) if ok else reason


def outputs(folder):
    return {p.relative_to(folder).as_posix(): p.read_bytes()
            for p in folder.rglob("*") if p.is_file()}


def pages(exe, root, log):
    for codec, stems in NAMES.items():
        folder = root / codec
        folder.mkdir()
        archive = folder / "unmarked.zip"
        names = [s + ".txt" for s in stems]
        items = {s: s.encode("utf-8") for s in names}
        with zipfile.ZipFile(archive, "w") as z:
            for name in names:
                z.writestr(Legacy(name, codec), items[name])
            # Tagged Unicode and a valid Info-ZIP Unicode Path must not
            # contribute ambiguous bytes to neighboring members' detection.
            items["标记过的 UTF-8.txt"] = b"tagged"
            z.writestr("标记过的 UTF-8.txt", b"tagged")
            field = Legacy("café-original.txt", "cp437")
            unicode_name = "正しい名前.txt"
            raw, _ = field._encodeFilenameFlags()
            payload = struct.pack("<BI", 1, zlib.crc32(raw)) + unicode_name.encode()
            field.extra = struct.pack("<HH", 0x7075, len(payload)) + payload
            items[unicode_name] = b"unicode path"
            z.writestr(field, items[unicode_name])
        before = archive.read_bytes()
        for args, out in [((), "auto"), (("--codepage", str(PAGES[codec])), "explicit")]:
            listed = run(exe, "list", archive, *args)["entries"]
            assert sorted(i["name"].replace("\\", "/") for i in listed) == sorted(items), (codec, out, listed)
            dest = folder / out
            run(exe, "extract", archive, dest, *args)
            assert outputs(dest) == items, (codec, out, outputs(dest))
            log.append(f"{codec}-{out}")
        run(exe, "extract", archive, folder / "one", "--include", names[0])
        assert outputs(folder / "one") == {names[0]: items[names[0]]}
        assert archive.read_bytes() == before
        log.append(f"{codec}-selection")


def collisions(exe, root, log):
    for index, pair in enumerate([["Readme.md", "README.md"], ["x.txt", "x.txt"],
                                  ["data", "data/file.txt"], ["a", "a/", "a/inside"],
                                  ["ab.txt", "AB.txt", "ab (1).txt"],
                                  ["test.png", "test.png", "Test.png"]]):
        folder = root / f"group-{index}"
        folder.mkdir()
        archive = folder / "issue.zip"
        names = ["safe.txt", *pair]
        content = [b"" if n.endswith("/") else
                   (b"\x89PNG\r\n\x1a\n" if n.endswith(".png") else b"entry-") + str(i).encode()
                   for i, n in enumerate(names)]
        with warnings.catch_warnings(), zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED) as z:
            warnings.simplefilter("ignore", UserWarning)
            for n, data in zip(names, content):
                z.writestr(n, data)
        before = archive.read_bytes()
        listing = run(exe, "list", archive)
        details = listing["details"]
        assert details["format"] == "zip" and not details["editable"]
        rows = listing["entries"]
        assert len(rows) == len(names)
        for item in details["conflicts"]:
            i = item["ordinal"] - 1
            assert names[i] == item["original"] and rows[i]["name"] == item["name"]
        expected = {row["name"].replace("\\", "/"): data
                    for row, data in zip(rows, content) if not row["is_dir"]}
        assert len({s.lower() for s in expected}) == len(expected)
        run(exe, "extract", archive, folder / "safe", "--include", "safe.txt")
        assert outputs(folder / "safe") == {"safe.txt": content[0]}
        run(exe, "extract", archive, folder / "full", "--overwrite", "rename")
        assert outputs(folder / "full") == expected
        log.append(f"numbered-{index}")
        aliases = [v["name"] for v in details["conflicts"]]
        args = [a for alias in aliases for a in ("--include", alias)]
        run(exe, "extract", archive, folder / "choice", *args)
        assert outputs(folder / "choice") == {n: expected[n] for n in aliases}
        log.append(f"by-ordinal-{index}")
        if pair[0].endswith(".png"):
            for alias in aliases:
                result = run(exe, "preview", archive, alias)
                assert base64.b64decode(result["data_url"].split(",")[1]) == expected[alias]
            run(exe, "preview", archive, pair[0], ok=False)
            log.append("unique-preview")
        occupied = folder / "occupied"
        occupied.mkdir()
        (occupied / aliases[0]).write_bytes(b"already here")
        old = outputs(occupied)
        for overwrite in ["error", "overwrite"]:
            run(exe, "extract", archive, occupied, "--overwrite", overwrite, ok=False)
            assert outputs(occupied) == old
        run(exe, "extract", archive, occupied, "--overwrite", "rename")
        assert (occupied / aliases[0]).read_bytes() == b"already here"
        assert sorted(outputs(occupied).values()) == sorted([*expected.values(), b"already here"])
        assert before == archive.read_bytes()
        log.append(f"existing-and-original-{index}")


def legacy_conflicts(exe, root, log):
    # The same bytes must be selected by directory position whether the name
    # came from a guessed code page, an explicit override or a UTF-8 tag.
    for codec, page in PAGES.items():
        folder = root / ("conflict-" + codec)
        folder.mkdir()
        archive = folder / "mixed.zip"
        stem = NAMES[codec][1]
        original = stem + ".png"
        unique = "第三项.txt"
        marker = b"outer-checksum-marker"
        names = [f"{stem} ({n}).png" for n in [1, 2]]
        contents = [b"\x89PNG\r\n\x1a\nfirst", b"\x89PNG\r\n\x1a\nsecond"]
        with warnings.catch_warnings(), zipfile.ZipFile(archive, "w") as z:
            warnings.simplefilter("ignore", UserWarning)
            for content in contents:
                z.writestr(Legacy(original, codec), content)
            z.writestr(unique, marker)
        pristine = archive.read_bytes()
        for choice, options in [("auto", []), ("explicit", ["--codepage", str(page)])]:
            listed = run(exe, "list", archive, *options)
            assert [e["name"].replace("\\", "/") for e in listed["entries"]] == names + [unique]
            assert [e["ordinal"] for e in listed["details"]["conflicts"]] == [1, 2]
            first = folder / (choice + "-first")
            run(exe, "extract", archive, first, "--include", names[0], *options)
            assert outputs(first) == {names[0]: contents[0]}
            other = run(exe, "preview", archive, names[1], *options)
            assert base64.b64decode(other["data_url"].split(",")[1]) == contents[1]
            target = folder / choice
            run(exe, "extract", archive, target, "--threads", "1", "--overwrite", "rename", *options)
            assert outputs(target) == {**dict(zip(names, contents)), unique: marker}
            assert archive.read_bytes() == pristine
            log.append(f"legacy-numbered-{codec}-{choice}")
        assert pristine.count(marker) == 1
        modified = pristine.replace(marker, b"X" * len(marker))
        archive.write_bytes(modified)
        strict = folder / "strict"
        reason = run(exe, "extract", archive, strict, "--include", names[0], ok=False)
        assert "CRC" in reason and not strict.exists(), reason
        saved = folder / "salvage"
        result = run(exe, "salvage-zip", archive, saved, "--include", names[1], "--codepage", str(page))
        assert result["verified_selection"] == 1 and result["archive_verified"] is False
        assert outputs(saved) == {names[1]: contents[1]} and archive.read_bytes() == modified
        log.append("legacy-verified-selection-" + codec)


def damaged(exe, root, log):
    archive = root / "broken.zip"
    with zipfile.ZipFile(archive, "w") as z:
        z.writestr("selected/a.txt", b"hello")
        z.writestr("selected/b.txt", b"world")
        z.writestr("other.bin", b"badly damaged payload")
    before = archive.read_bytes().replace(b"badly damaged payload", b"badly DAMAGED payload")
    archive.write_bytes(before)
    for policy in ["error", "rename", "skip"]:
        dest = root / ("strict-" + policy)
        reason = run(exe, "extract", archive, dest, "--include", "selected/", "--overwrite", policy, ok=False)
        assert "CRC" in reason and not dest.exists(), reason
        log.append(f"crc-outside-{policy}")
    dest = root / "safe-output"
    result = run(exe, "salvage-zip", archive, dest, "--include", "selected/")
    assert result["archive_verified"] is False and result["verified_selection"] == 2
    expected = {"selected/a.txt": b"hello", "selected/b.txt": b"world"}
    assert outputs(dest) == expected
    log.append("selective-verified-output")
    for i, flags in enumerate([[], ["--include", "other.bin"], ["--include", "selected/a.txt", "--include", "other.bin"],
                               ["--include", "selected/a.txt", "--overwrite", "overwrite"], ["--include", "missing.txt"]]):
        invalid = root / f"invalid-{i}"
        run(exe, "salvage-zip", archive, invalid, *flags, ok=False)
        assert not invalid.exists()
        log.append(f"refuse-{i}")
    run(exe, "salvage-zip", archive, dest, "--include", "selected/a.txt", ok=False)
    assert outputs(dest) == expected and before == archive.read_bytes()
    log.append("no-overwrite")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--cli", type=Path, required=True)
    parser.add_argument("--receipt", type=Path, required=True)
    parser.add_argument("--single-names", action="store_true", help="Also check 208 short, isolated names")
    args = parser.parse_args()
    log = []
    with tempfile.TemporaryDirectory(prefix="qz-ordinal-") as folder:
        root = Path(folder)
        for case in (pages, collisions, damaged, legacy_conflicts):
            case(args.cli.resolve(), root, log)
        additional = single_names(args.cli.resolve(), root) if args.single_names else []
    report = dict(cli_sha256=hashlib.sha256(args.cli.read_bytes()).hexdigest(),
                  passed=log, total=len(log), single_names=additional)
    args.receipt.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print(f"ZIP interoperability and recovery: {len(log)} checks passed")


if __name__ == "__main__":
    main()

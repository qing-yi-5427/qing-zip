"""Deterministic ordinary ZIPs only. No streams, nested archives or special paths."""
import zipfile

from browser_scale import fixture
from host import digest, require


TREE = "目录树.zip"
SEARCH = "照片集.zip"
SMALL = "对照.zip"
PHOTOS = 100_000
FOLDERS = 50_000
SMALL_FILES = ["01.txt", "02.txt", "03.txt"]
JOBS = {"春日影集.zip": 8700, "会议资料.zip": 7200}


SHA = {
    TREE: "843463e5f2d9c4cae855c408174aff31c02e31d478810dfa609bf771b3bc3afd",
    SEARCH: "4b62052db9f781ba2376377b551cde02f3f6e144225b47f6360528076f6d3e4a",
    SMALL: "508a55b9021dbfaf0315bf9ac54c735464881be2445c0d9b1f8fefcf504af8e0",
    "春日影集.zip": "6e4f929eefa56b078f6231b7ec348ff830243f8dcd204e0f9329b0a5e5392e0a",
    "会议资料.zip": "271463ddfd205158cecc2a74569f4a585352a1cc3b8a3daae2d118f824b7f46c",
}


def payload(stem, i):
    return f"qing-zip {stem} {i:05}\n".encode() * 8


def generate(root, name):
    if name == TREE:
        return fixture(root, name, (f"A{i:05}/B{i:05}/note.txt" for i in range(FOLDERS)))
    if name == SEARCH:
        return fixture(root, name, (f"照片-{i * 31033 % PHOTOS:05}.txt" for i in range(PHOTOS)))
    if name == SMALL:
        return fixture(root, name, SMALL_FILES)
    require(name in JOBS, "Unplanned archive")
    path = root / name
    with zipfile.ZipFile(path, "x") as archive:
        for i in range(JOBS[name]):
            info = zipfile.ZipInfo(f"{path.stem}-{i:05}.txt", date_time=(2025, 8, 18, 9, 30, 0))
            archive.writestr(info, payload(path.stem, i), compress_type=zipfile.ZIP_DEFLATED)
    return path


def identity(inputs):
    return {file.name: digest(file) for file in inputs}

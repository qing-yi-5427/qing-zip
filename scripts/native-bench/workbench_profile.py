"""Exercise first-run import without loading the historical web engine.

The minimal synthetic database was created in memory with rusty-leveldb
4.0.2 and one entry from native/src/preferences/legacy/tests.rs. It is a
known input to the shipping binary, not evidence of an old app launch.
"""
from functools import partial

from host import environment
from workbench import ROOT, main, require
from workbench_upgrade import migration, source_files


# One batch, one _http://tauri.localhost\0\x01qing-preferences key.
DATABASE = {
    "000003.log": (
        "3c08b7cea3000101000000000000000100000001295f687474703a2f2f74617572692e6c6f63616c"
        "686f7374000171696e672d707265666572656e6365736b017b227468656d65223a226461726b222c"
        "226f7665727772697465223a22736b6970222c2273616d65466f6c646572223a66616c73652c2264"
        "6565704c696d697473223a7b226465707468223a342c22726573657276655f6279746573223a3432"
        "39343936373239367d7d"
    ),
    "CURRENT": (
        "4d414e49464553542d3030303030310a"
    ),
    "MANIFEST-000001": (
        "957cb9c5220001011a6c6576656c64622e4279746577697365436f6d70617261746f720200030204"
        "00"
    ),
}


def synthetic_settings(profile, sample, out, result):
    root = profile.parent
    require(root == root.resolve(strict=True) and root.name.startswith("qing-native-")
            and root.is_relative_to((ROOT / "evidence").resolve(strict=True))
            and profile == root / "profile" and not profile.exists() and sample.parent == root,
            "Expected a disposable profile next to the synthetic archive")
    environment(profile, False, {})
    target = profile / "local/dev.openarchive.app/EBWebView/Default/Local Storage/leveldb"
    target.mkdir(parents=True, exist_ok=False)
    for name, value in DATABASE.items():
        with (target / name).open("xb") as stream:
            stream.write(bytes.fromhex(value))
    result["baseline"] = dict(
        synthetic=True, database=source_files(target),
        written=dict(theme="dark", overwrite="skip", sameFolder=False,
                     deepLimits=dict(depth=4, reserve_bytes=4294967296)),
    )
    return target


if __name__ == "__main__":
    raise SystemExit(main({"synthetic": partial(migration, prepare=synthetic_settings)}))

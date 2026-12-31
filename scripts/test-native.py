"""Run UI crate tests with disposable, app-local state. No shell integration."""
import os
from pathlib import Path
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[1]


def main():
    with tempfile.TemporaryDirectory(prefix="qing-ui-tests-") as directory:
        root = Path(directory)
        env = dict(os.environ, QING_ZIP_ISOLATED="1")
        for name in ("LOCALAPPDATA", "APPDATA", "TEMP", "TMP"):
            (root / name).mkdir()
            env[name] = str(root / name)
        return subprocess.call(
            ["cargo", "test", "--locked", "--manifest-path", "native/Cargo.toml", *sys.argv[1:]],
            cwd=ROOT, env=env,
        )


if __name__ == "__main__":
    sys.exit(main())

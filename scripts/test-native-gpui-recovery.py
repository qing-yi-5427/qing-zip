"""Run the pinned GPUI recovery methods on inert Rust stand-ins, offline.

Requires the locked GPUI crate in the read-only Cargo cache and rustc. The test
binary contains no GPUI, Win32 or graphics library calls. Never use a live
display reset or resource pressure as a substitute for these injected failures.
"""
from pathlib import Path
import os
import subprocess
import tempfile

import native_gpui as gpui


def section(text: str, begin: str, end: str) -> str:
    gpui.check(text.count(begin) == 1, f"ambiguous recovery method {begin!r}")
    start = text.index(begin)
    return text[start:text.index(end, start)]


def implementation(root: Path) -> str:
    def source(file):
        return (root / f"{file}.rs").read_text("utf-8")

    renderer = source("directx_renderer")
    platform = source("platform")
    events = source("events")
    for text in (platform, events):
        gpui.check("WM_GPUI_GPU_DEVICE_LOST" not in text, "legacy device pointer message")
    gpui.check("SendMessageW" not in section(platform, "    fn recovery_sender(", "impl Platform for"),
               "synchronous recovery message")
    destroy = section(events, "    fn handle_destroy_msg(", "    fn handle_mouse_move_msg(")
    gpui.check(destroy.index("self.destroyed.set(true)") < destroy.index("callback();"),
               "window still eligible during close callback")
    gpui.check("ManuallyDrop" not in renderer, "manually dropped DirectX owner")
    return "\n".join((
        section(renderer, "pub(crate) struct DirectXRenderer {", "struct WindowSurface {"),
        section(renderer, "impl DirectXRenderer {\n    pub(crate) fn new(", "impl WindowSurface {"),
        "impl WindowSurface {",
        section(renderer, "    fn resize(&mut self, width: u32,", "    fn draw_shadows("),
        "}",
        "impl DirectXResources {",
        section(renderer, "    fn recreate_resources(", "\n}\n\nimpl DirectXRenderPipelines"),
        "}",
        section(source("directx_devices"), "pub(crate) fn try_to_recover_from_device_lost",
                "#[derive(Clone)]"),
        section(platform, "fn recover_gpu_device()", "const PLATFORM_WINDOW_CLASS_NAME:"),
        section(platform, "fn live_window(", "pub(crate) struct WindowCreationInfo"),
        "impl WindowsPlatformInner {",
        section(platform, "    async fn install_gpu_recovery(", "    fn new(context:"),
        "}",
        "impl WindowsWindowInner {",
        section(events, "    pub(super) fn draw_window(", "    #[inline]\n    fn parse_char_message("),
        "}",
    ))


def main():
    with tempfile.TemporaryDirectory(prefix="qing-gpui-recovery-") as folder:
        work = Path(folder).resolve()
        bundle = work / "verified"
        gpui.prepare(bundle)
        code = implementation(bundle / gpui.NAME / "src/platform/windows")
        (work / "actual.rs").write_text(code, encoding="utf-8")
        fixture = Path(__file__).with_suffix(".rs")
        (work / "recovery.rs").write_bytes(fixture.read_bytes())
        executable = work / ("recovery.exe" if os.name == "nt" else "recovery")
        env = {**os.environ, "TEMP": str(work), "TMP": str(work), "TMPDIR": str(work)}
        subprocess.run(["rustc", "--edition=2024", "--test", "-Dwarnings", "recovery.rs", "-o", executable],
                       cwd=work, env=env, check=True, timeout=90)
        subprocess.run([executable], cwd=work, env=env, check=True, timeout=30)


if __name__ == "__main__":
    main()

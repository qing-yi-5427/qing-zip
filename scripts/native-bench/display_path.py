"""Read the current signal timing for just the target GDI monitor. Never set a mode."""
from __future__ import annotations

import ctypes as c
from ctypes import wintypes as w
from fractions import Fraction

from host import require, user


class Luid(c.Structure):
    _fields_ = [("low", w.DWORD), ("high", w.LONG)]


class Rate(c.Structure):
    _fields_ = [("numerator", w.UINT), ("denominator", w.UINT)]

    def pair(self):
        return [self.numerator, self.denominator]


class Source(c.Structure):
    _fields_ = [("adapter", Luid), ("id", w.UINT), ("mode", w.UINT), ("status", w.UINT)]


class Target(c.Structure):
    _fields_ = [("adapter", Luid), ("id", w.UINT), ("mode", w.UINT),
                ("technology", w.UINT), ("rotation", w.UINT), ("scaling", w.UINT),
                ("refresh", Rate), ("scan", w.UINT), ("available", w.BOOL), ("status", w.UINT)]


class PathInfo(c.Structure):
    _fields_ = [("source", Source), ("target", Target), ("flags", w.UINT)]


class Signal(c.Structure):
    _fields_ = [("pixel_rate", c.c_ulonglong), ("horizontal", Rate), ("vertical", Rate),
                ("width", w.UINT), ("height", w.UINT), ("total", w.UINT * 2),
                ("video", w.UINT), ("scan", w.UINT)]


class Mode(c.Structure):
    # DISPLAYCONFIG_MODE_INFO's union is 48 bytes. Read only target signal modes.
    _fields_ = [("kind", w.UINT), ("id", w.UINT), ("adapter", Luid), ("signal", Signal)]


class Name(c.Structure):
    _fields_ = [("kind", w.UINT), ("size", w.UINT), ("adapter", Luid),
                ("id", w.UINT), ("device", w.WCHAR * 32)]


user.GetDisplayConfigBufferSizes.argtypes = [w.UINT, c.POINTER(w.UINT), c.POINTER(w.UINT)]
user.GetDisplayConfigBufferSizes.restype = w.LONG
user.QueryDisplayConfig.argtypes = [w.UINT, c.POINTER(w.UINT), c.POINTER(PathInfo),
                                    c.POINTER(w.UINT), c.POINTER(Mode), w.LPVOID]
user.QueryDisplayConfig.restype = w.LONG
user.DisplayConfigGetDeviceInfo.argtypes = [c.POINTER(Name)]
user.DisplayConfigGetDeviceInfo.restype = w.LONG


def signal_mode(path, modes, count):
    target = path.target
    require(path.flags & 1 and target.available and target.mode < count,
            "Inactive or disconnected display")
    mode = modes[target.mode]
    require(mode.kind == 2 and mode.id == target.id and bytes(mode.adapter) == bytes(target.adapter),
            "Ambiguous target signal")
    num, den = mode.signal.vertical.pair()
    require(num and den and 30 <= num / den <= 500 and mode.signal.scan in (0, 1),
            "Missing, interlaced or unsupported signal frequency")
    hz = Fraction(num, den)
    return dict(signal_hz=[num, den], path_hz=target.refresh.pair(),
                hz=float(hz), period_ms=float(1000 / hz),
                signal_pixels=[mode.signal.width, mode.signal.height],
                active_luid=f"0x{target.adapter.high & 0xffffffff:08X}_0x{target.adapter.low:08X}")


def current_mode(device):
    require([c.sizeof(t) for t in (PathInfo, Mode, Name)] == [72, 64, 84],
            "Unexpected Windows display ABI")
    paths, modes = w.UINT(), w.UINT()
    active = 2  # QDC_ONLY_ACTIVE_PATHS
    status = user.GetDisplayConfigBufferSizes(active, c.byref(paths), c.byref(modes))
    if status:
        raise c.WinError(status)
    require(0 < paths.value <= 128 and 0 < modes.value <= 512, "Unsupported topology")
    links, slots = (PathInfo * paths.value)(), (Mode * modes.value)()
    status = user.QueryDisplayConfig(active, c.byref(paths), links, c.byref(modes), slots, None)
    if status:
        raise c.WinError(status)
    matches = []
    for path in links[:paths.value]:
        info = Name(1, c.sizeof(Name), path.source.adapter, path.source.id)
        status = user.DisplayConfigGetDeviceInfo(c.byref(info))
        if status:
            raise c.WinError(status)
        if info.device.casefold() == device.casefold():
            matches.append(signal_mode(path, slots, modes.value))
    require(len(matches) == 1, "Target display is missing or cloned")
    return matches[0]

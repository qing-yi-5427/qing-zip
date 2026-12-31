"""Temporary, PID-filtered DXGI ETW session for an owned private desktop.

No kernel providers, stackwalk, DWM data, existing session or privilege changes.
The temporary ETL never leaves the disposable profile. Do not publish raw ETL.
"""
from __future__ import annotations

from contextlib import contextmanager
import ctypes as c
from ctypes import wintypes as w
from datetime import datetime, timezone
import re
import struct
import sys
import time
import uuid
import xml.etree.ElementTree as etree

import win32evtlog

from host import require
from metrics import job_memory


DXGI = uuid.UUID("ca11c036-0102-4a2d-a6ad-f03cfed5d3c9")
PRESENT_IDS = (42, 43, 55, 56, 178, 179)
GUID = c.c_byte * 16
ULONG, UINT64 = w.ULONG, c.c_ulonglong
advapi = c.WinDLL("advapi32", use_last_error=True)
NOT_FOUND = 4201  # ERROR_WMI_INSTANCE_NOT_FOUND


class Wnode(c.Structure):
    _fields_ = [("BufferSize", ULONG), ("ProviderId", ULONG), ("HistoricalContext", UINT64),
                ("TimeStamp", UINT64), ("Guid", GUID), ("ClientContext", ULONG), ("Flags", ULONG)]


class Properties(c.Structure):
    _fields_ = [("Wnode", Wnode)] + [(name, ULONG) for name in (
        "BufferSize", "MinimumBuffers", "MaximumBuffers", "MaximumFileSize", "LogFileMode",
        "FlushTimer", "EnableFlags", "AgeLimit", "NumberOfBuffers", "FreeBuffers", "EventsLost",
        "BuffersWritten", "LogBuffersLost", "RealTimeBuffersLost")] + [
        ("LoggerThreadId", w.HANDLE), ("LogFileNameOffset", ULONG), ("LoggerNameOffset", ULONG)]


class Session(c.Structure):
    _fields_ = [("props", Properties), ("name", w.WCHAR * 128), ("file", w.WCHAR * 1024)]


class Filter(c.Structure):
    _fields_ = [("Ptr", UINT64), ("Size", ULONG), ("Type", ULONG)]


class Enable(c.Structure):
    _fields_ = [("Version", ULONG), ("EnableProperty", ULONG), ("ControlFlags", ULONG),
                ("SourceId", GUID), ("EnableFilterDesc", c.POINTER(Filter)), ("FilterDescCount", ULONG)]


advapi.StartTraceW.argtypes = [c.POINTER(UINT64), w.LPCWSTR, c.POINTER(Properties)]
advapi.StartTraceW.restype = ULONG
advapi.ControlTraceW.argtypes = [UINT64, w.LPCWSTR, c.POINTER(Properties), ULONG]
advapi.ControlTraceW.restype = ULONG
advapi.EnableTraceEx2.argtypes = [UINT64, c.POINTER(GUID), ULONG, w.BYTE, UINT64, UINT64,
                                  ULONG, c.POINTER(Enable)]
advapi.EnableTraceEx2.restype = ULONG


def session(identity, path=None):
    block = Session()
    p = block.props
    p.Wnode.BufferSize = c.sizeof(block)
    p.Wnode.Guid = GUID.from_buffer_copy(identity.bytes_le)
    p.Wnode.ClientContext = 1  # QPC
    p.Wnode.Flags = 0x20000  # WNODE_FLAG_TRACED_GUID
    p.BufferSize, p.MinimumBuffers, p.MaximumBuffers = 64, 32, 64
    p.MaximumFileSize, p.LogFileMode = 16, 1  # MiB, sequential
    p.LoggerNameOffset, p.LogFileNameOffset = Session.name.offset, Session.file.offset
    if path is not None:
        block.file = str(path)
    return block


def enable(handle, pids):
    require(1 <= len(pids) <= 8 and all(p > 0 for p in pids), "ETW PID filter out of range")
    members = (ULONG * len(pids))(*pids)
    raw = struct.pack("<BBH6H", 1, 0, len(PRESENT_IDS), *PRESENT_IDS)
    ids = c.create_string_buffer(raw, len(raw))
    filters = (Filter * 2)(
        Filter(c.addressof(members), c.sizeof(members), 0x80000004),  # EVENT_FILTER_TYPE_PID
        Filter(c.addressof(ids), c.sizeof(ids), 0x80000200),  # EVENT_FILTER_TYPE_EVENT_ID
    )
    flags = Enable(2, 0, 0, GUID(), filters, 2)
    provider = GUID.from_buffer_copy(DXGI.bytes_le)
    error = advapi.EnableTraceEx2(handle, c.byref(provider), 1, 5, 0, 0, 2000, c.byref(flags))
    if error:
        raise c.WinError(error)


def stop(handle, name, identity, row):
    result = session(identity)
    error = advapi.ControlTraceW(handle, None, c.byref(result.props), 1)
    row.update(stop_status=error, events_lost=result.props.EventsLost,
               buffers_lost=result.props.LogBuffersLost, buffers=result.props.BuffersWritten)
    # Query only this unique name. Never open, stop or reuse a foreign logger.
    for _ in range(20):
        probe = session(identity)
        status = advapi.ControlTraceW(0, name, c.byref(probe.props), 0)
        row["query_after_stop"] = status
        if status == NOT_FOUND:
            row["confirmed_stopped"] = True
            return
        if status != 0:
            raise c.WinError(status)
        require(bytes(probe.props.Wnode.Guid) == identity.bytes_le, "Logger identity changed")
        if error:
            error = advapi.ControlTraceW(handle, None, c.byref(result.props), 1)
        time.sleep(.05)
    raise RuntimeError("Could not confirm ETW session shutdown " + name)


@contextmanager
def tracing(app, hwnd, row):
    """Enable only events from the current Job. No fallback to an unfiltered trace."""
    require(sys.getwindowsversion().major >= 10 and c.sizeof(Properties) == 120 and
            c.sizeof(Enable) == 48 and c.sizeof(Filter) == 16, "Unsupported ETW ABI")
    app.check(hwnd)
    members = job_memory(app)["members"]
    pids = sorted(m["pid"] for m in members)
    require(1 <= len(pids) <= 8 and app.pid in pids and pids == app.pids(),
            "Need 1 to 8 live Job members")
    identity = uuid.uuid4()
    name = "QingBenchDXGI-" + identity.hex
    path = app.profile / "temp" / (name + ".etl")
    require(path.parent.resolve().parent == app.profile and not path.exists(),
            "Expected an unused ETL in the disposable profile")
    row.update(name=name, provider=str(DXGI), pids=pids, confirmed_stopped=False,
               images={m["pid"]: m["image"] for m in members})
    block, handle = session(identity, path), UINT64()
    print("Starting temporary DXGI trace", name, "for", pids, flush=True)
    error = advapi.StartTraceW(c.byref(handle), name, c.byref(block.props))
    if error:
        row["start_error"] = error
        raise c.WinError(error)
    try:
        require(pids == app.pids(), "Job changed while starting the trace")
        enable(handle, pids)
        yield path
        require(pids == app.pids(), "Job changed during the trace")
    finally:
        stop(handle, name, identity, row)
        print("Stopped", name, row["confirmed_stopped"], flush=True)
    require(not row["stop_status"] and not row["events_lost"] and not row["buffers_lost"],
            "Incomplete ETW capture")


def timestamp(value):
    """Convert the ETW XML UTC timestamp to integer ticks of 100 ns."""
    match = re.fullmatch(r"(\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d)\.(\d{1,9})Z", value)
    require(match, "Unsupported ETW timestamp")
    seconds = datetime.fromisoformat(match[1]).replace(tzinfo=timezone.utc)
    return int(seconds.timestamp()) * 10_000_000 + int((match[2] + "0000000")[:7])


def decode(text, pids):
    event = etree.fromstring(text)
    system = event.find("{*}System")
    require(uuid.UUID(system.find("{*}Provider").get("Guid")) == DXGI, "Unexpected provider")
    execution = system.find("{*}Execution")
    pid = int(execution.get("ProcessID"))
    kind = int(system.findtext("{*}EventID"))
    require(pid in pids and kind in PRESENT_IDS, "Unrequested event, discarding this trace")
    stamp = timestamp(system.find("{*}TimeCreated").get("SystemTime"))
    fields = {node.get("Name"): int(node.text, 0)
              for node in event.findall("{*}EventData/{*}Data")}
    return stamp, pid, int(execution.get("ThreadID")), kind, fields


def events(path, pids):
    source = win32evtlog.EvtQuery(str(path), win32evtlog.EvtQueryFilePath |
                                  win32evtlog.EvtQueryForwardDirection,
                                  "*[System[Provider[@Name='Microsoft-Windows-DXGI']]]")
    result = []
    try:
        while batch := win32evtlog.EvtNext(source, 128):
            for event in batch:
                text = win32evtlog.EvtRender(event, win32evtlog.EvtRenderEventXml)
                result.append(decode(text, pids))
    finally:
        source.Close()
    require(result, "No DXGI events found for the Job")
    return result

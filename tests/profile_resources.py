"""Process-tree sampling, plus WDDM and optional NVML counters on Windows."""
import ctypes as c
import os
import threading
import time

import psutil


class Raw(c.Structure):
    _fields_ = [("status", c.c_uint), ("time", c.c_uint * 2), ("first", c.c_longlong),
                ("second", c.c_longlong), ("multi", c.c_uint)]


class Item(c.Structure):
    _fields_ = [("name", c.c_wchar_p), ("value", Raw)]


class Engines:
    """WDDM counters isolate the draft from unrelated desktop GPU usage."""

    def __init__(self):
        self.api = c.WinDLL("pdh.dll")
        self.query = c.c_void_p()
        self.handles = []
        self.previous = {}
        if self.api.PdhOpenQueryW(None, 0, c.byref(self.query)):
            return
        for path in (r"\GPU Engine(*)\Running Time", r"\GPU Process Memory(*)\Dedicated Usage"):
            handle = c.c_void_p()
            if self.api.PdhAddEnglishCounterW(self.query, path, 0, c.byref(handle)):
                return
            self.handles.append(handle)

    def close(self):
        if self.query:
            self.api.PdhCloseQuery(self.query)

    def values(self, handle):
        size, count = c.c_ulong(), c.c_ulong()
        read = self.api.PdhGetRawCounterArrayW
        read(handle, c.byref(size), c.byref(count), None)
        if size.value:
            buf = c.create_string_buffer(size.value)
            if not read(handle, c.byref(size), c.byref(count), buf):
                array = c.cast(buf, c.POINTER(Item))
                for i in range(count.value):
                    if array[i].value.status <= 1:
                        yield array[i].name, array[i].value.first

    def read(self, pids):
        if len(self.handles) != 2 or self.api.PdhCollectQueryData(self.query):
            return []
        prefix = tuple(f"pid_{pid}_" for pid in pids)
        own = prefix[0]
        # Engine running times are in 100 ns units. Keep the busiest draft
        # engine per interval, without summing concurrently active engines.
        compute = decode = 0
        for name, value in self.values(self.handles[0]):
            if name.startswith(prefix):
                delta = value - self.previous.get(name, 0)
                self.previous[name] = value
                if name.startswith(own) and "Copy" not in name:
                    compute = max(compute, delta)
                if "VideoDecode" in name:
                    decode = max(decode, delta)
        vram = sum(v for n, v in self.values(self.handles[1]) if n.startswith(prefix))
        return [compute, decode, vram >> 20]


class Monitor:
    def __init__(self):
        self.api = None
        self.device = c.c_void_p()
        if os.name == "nt":
            try:
                api = c.WinDLL("nvml.dll")
                if api.nvmlInit_v2() == 0:
                    if api.nvmlDeviceGetHandleByIndex_v2(0, c.byref(self.device)) == 0:
                        self.api = api
                    else:
                        api.nvmlShutdown()
            except (OSError, AttributeError):
                pass
        self.samples = []
        self.engines = Engines() if os.name == "nt" else None
        self.end = threading.Event()
        self.before = psutil.disk_io_counters()
        self.disk = {}

    def start(self, pid):
        thread = threading.Thread(target=self.sample, args=(psutil.Process(pid),), daemon=True)
        thread.start()
        self.thread = thread

    def stop(self):
        self.end.set()
        self.thread.join()
        if self.engines:
            self.engines.close()
        if self.api:
            self.api.nvmlShutdown()
        after = psutil.disk_io_counters()
        if self.before and after:
            self.disk = dict(system_read_mib=(after.read_bytes - self.before.read_bytes) >> 20,
                             system_write_mib=(after.write_bytes - self.before.write_bytes) >> 20)
        return self.samples

    def device_stats(self):
        if self.api:
            util = (c.c_uint * 2)()
            mem = (c.c_ulonglong * 3)()
            dec, period = c.c_uint(), c.c_uint()
            if (self.api.nvmlDeviceGetUtilizationRates(self.device, c.byref(util)) == 0 and
                    self.api.nvmlDeviceGetMemoryInfo(self.device, c.byref(mem)) == 0 and
                    self.api.nvmlDeviceGetDecoderUtilization(self.device, c.byref(dec), c.byref(period)) == 0):
                return [util[0], util[1], dec.value, mem[2] >> 20]
        return [None] * 4

    def sample(self, parent):
        start = time.perf_counter()
        counts = {}
        psutil.cpu_percent()
        while not self.end.is_set():
            now = time.perf_counter()
            rss = 0
            try:
                tree = [parent, *parent.children()]
                for p in tree:
                    try:
                        with p.oneshot():
                            rss += p.memory_info().rss
                            cpu = p.cpu_times()
                            io = p.io_counters()
                            counts[p.pid] = cpu.user + cpu.system, io.read_bytes, io.write_bytes
                    except psutil.Error:
                        continue
            except psutil.Error:
                break
            if not counts:
                break
            cpu, read, write = map(sum, zip(*counts.values()))
            self.samples.append([round(now - start, 3), round(cpu, 3), rss >> 20, read >> 20, write >> 20,
                                 *self.device_stats(), psutil.cpu_percent()]
                                + (self.engines.read([p.pid for p in tree]) if self.engines else []))
            self.end.wait(max(0, .1 - (time.perf_counter() - now)))

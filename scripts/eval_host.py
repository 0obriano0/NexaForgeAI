"""Private Windows host for the offline v1 runs. Python standard library only."""
import ctypes as C
import hashlib
import http.client
import json
import os
from pathlib import Path
import re
import secrets
import socket
import subprocess
import threading
import time

ROOT = Path(__file__).resolve().parents[1]
DATA = Path("E:/NexaForgeData")
MODELS = Path("E:/AI-Models")
BUILD = "b13368"
ENGINE = DATA / "engines" / "llama.cpp" / BUILD
EXE = "llama-server.exe"
HOST = "127.0.0.1"
GIB = 1 << 30


def require(ok, message):
    if not ok:
        raise RuntimeError(message)


def digest(path):
    with path.open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def verify_engine():
    pins = json.loads((ROOT / "src-tauri/src/engines/b13368.json").read_text("utf-8"))
    require(ENGINE.resolve() == ENGINE, "Unexpected engine directory")
    for dll in ENGINE.glob("*.dll"):
        require(dll.name in pins, "Unlisted engine DLL")
    for name, expected in pins.items():
        path = ENGINE / name
        require(path.resolve() == path and digest(path) == expected, "Engine mismatch: " + name)
    return pins[EXE]


class Memory:
    """Capture whole-machine device and physical memory, including load and warm-up."""
    def __init__(self):
        self.nv = C.WinDLL(str(Path(os.environ["SystemRoot"]) / "System32/nvml.dll"))
        self.kernel = C.WinDLL("kernel32", use_last_error=True)
        self.device = C.c_void_p()
        name = C.create_string_buffer(128)
        require(self.nv.nvmlInit_v2() == 0, "NVML unavailable")
        require(self.nv.nvmlDeviceGetHandleByIndex_v2(0, C.byref(self.device)) == 0, "No GPU")
        require(self.nv.nvmlDeviceGetName(self.device, name, len(name)) == 0, "No GPU name")
        self.name = name.value.decode()
        require("RTX 5080" in self.name, "Expected RTX 5080")
        self.stop = threading.Event()
        self.error = None
        self.peak = {"ramGiB": 0, "vramGiB": 0}
        self.lock = threading.Lock()
        self.question_peak = 0
        self.worker = threading.Thread(target=self.watch, daemon=True)

    def sample(self):
        # MEMORYSTATUSEX starts with two DWORDs followed by seven DWORDLONGs.
        ram = (C.c_ulonglong * 8)(64)
        gpu = (C.c_ulonglong * 3)()
        require(self.kernel.GlobalMemoryStatusEx(C.byref(ram)), "No RAM data")
        require(self.nv.nvmlDeviceGetMemoryInfo(self.device, C.byref(gpu)) == 0, "No VRAM data")
        return dict(ramGiB=(ram[1]-ram[2])/GIB, vramGiB=gpu[2]/GIB,
                    ramFreeGiB=ram[2]/GIB, vramFreeGiB=gpu[1]/GIB)

    def start_question(self):
        with self.lock:
            self.question_start = self.question_peak = self.sample()["vramGiB"]

    def question_usage(self):
        # Preserve the first answer even if telemetry fails just after generation.
        with self.lock:
            try:
                end = self.sample()["vramGiB"]
                self.question_peak = max(self.question_peak, end)
            except Exception as ex:
                self.error = str(ex)
                end = None
            return dict(vramStartGiB=self.question_start, vramEndGiB=end,
                        vramPeakGiB=self.question_peak)

    def watch(self):
        try:
            while not self.stop.is_set():
                with self.lock:
                    point = self.sample()
                    self.question_peak = max(self.question_peak, point["vramGiB"])
                for field in self.peak:
                    self.peak[field] = max(self.peak[field], point[field])
                self.stop.wait(0.1)
        except Exception as ex:
            self.error = str(ex)

    def __enter__(self):
        self.worker.start()
        return self

    def __exit__(self, *exc):
        self.stop.set()
        self.worker.join()
        self.nv.nvmlShutdown()


def job_for(child):
    # KILL_ON_JOB_CLOSE prevents a surviving model server after a runner crash.
    k = C.WinDLL("kernel32", use_last_error=True)
    k.CreateJobObjectW.restype = C.c_void_p
    handle = C.c_void_p(k.CreateJobObjectW(None, None))
    require(handle.value, "Cannot create process job")
    try:
        # JOBOBJECT_EXTENDED_LIMIT_INFORMATION, Windows x64
        require(C.sizeof(C.c_void_p) == 8, "Requires 64-bit Python")
        info = (C.c_uint32 * 36)()
        info[4] = 0x2000
        require(k.SetInformationJobObject(handle, 9, C.byref(info), C.sizeof(info)), "Job setup")
        require(k.AssignProcessToJobObject(handle, C.c_void_p(int(child._handle))), "Job attach")
        return k, handle
    except BaseException:
        k.CloseHandle(handle)
        raise


class Server:
    def __init__(self, path, cpu, layers):
        self.requested = layers
        self.key = secrets.token_hex(32)
        self.cpu = cpu
        self.observed = set()
        self.gpu = False
        self.layers = None
        self.path = path
        self.job = None
        self.child = None
        with socket.socket() as s:
            s.bind((HOST, 0))
            self.port = s.getsockname()[1]

    def observe(self):
        for raw in self.child.stdout:
            # Discard all free-text output, including any prompt or answer echoes.
            line = raw.decode("utf-8", "replace")
            if "CUDA0 model buffer size" in line and re.search(r"=\s*[1-9]", line):
                self.gpu = True
            layers = re.search(r"offloaded (\d+)/(\d+) layers to GPU", line)
            if layers and layers[1] == (layers[2] if self.requested == "all" else self.requested):
                self.layers = int(layers[1])
            match = re.search(r"tensor blk\.(\d+)\.ffn_\w*exps\.weight .*buffer type overridden to (?:CPU|CUDA_Host)", line)
            if match:
                self.observed.add(int(match[1]))

    def __enter__(self):
        env = {k: os.environ[k] for k in ("SystemRoot", "TEMP", "TMP", "LOCALAPPDATA", "WINDIR")}
        env.update(PATH=str(Path(env["SystemRoot"]) / "System32"), LLAMA_API_KEY=self.key)
        args = [str(ENGINE / EXE), "--host", HOST, "--port", str(self.port),
                "--offline", "--no-ui", "--no-mmproj", "--device", "CUDA0",
                "--fit", "off", "--lazy-mode", "auto", "--n-gpu-layers", self.requested,
                "--ctx-size", "8192", "--parallel", "1", "--no-context-shift",
                "--reasoning", "off", "--log-verbosity", "5", "--log-colors", "off",
                "--alias", "local-eval", "-m", str(self.path)]
        if self.cpu:
            args += ["--n-cpu-moe", str(self.cpu)]
        try:
            self.child = subprocess.Popen(args, env=env, cwd=ENGINE, stdin=subprocess.DEVNULL,
                                          stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                                          creationflags=subprocess.CREATE_NO_WINDOW)
            self.job = job_for(self.child)
            self.reader = threading.Thread(target=self.observe, daemon=True)
            self.reader.start()
            deadline = time.monotonic() + 240
            while time.monotonic() < deadline:
                require(self.child.poll() is None, "Loader exited before ready")
                if self.gpu and self.layers and self.observed == set(range(self.cpu)):
                    conn = http.client.HTTPConnection(HOST, self.port, timeout=2)
                    try:
                        conn.request("GET", "/health", headers=self.headers())
                        if conn.getresponse().status == 200:
                            return self
                    except OSError:
                        pass
                    finally:
                        conn.close()
                time.sleep(0.2)
            raise RuntimeError("Health or GPU placement check timed out")
        except BaseException:
            self.__exit__()
            raise

    def headers(self):
        return {"Authorization": "Bearer " + self.key, "Content-Type": "application/json"}

    def __exit__(self, *exc):
        if self.job:
            k, handle = self.job
            k.CloseHandle(handle)
        if self.child:
            if not self.job and self.child.poll() is None:
                self.child.kill()
            self.child.wait(timeout=15)
            if hasattr(self, "reader"):
                self.reader.join(timeout=5)
            self.child.stdout.close()

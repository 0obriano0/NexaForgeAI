"""Local PyAV regression test. Use the independent studio interpreter."""
import importlib.util
from pathlib import Path
from tempfile import TemporaryDirectory

import av

root = Path(__file__).resolve().parents[1]
spec = importlib.util.spec_from_file_location("studio", root / "src-tauri/studio/worker.py")
studio = importlib.util.module_from_spec(spec)
spec.loader.exec_module(studio)


def frames(width):
    for _ in range(80):
        frame = av.VideoFrame(width, 36, "rgb24")
        plane = frame.planes[0]
        plane.update(bytes([width]) * plane.buffer_size)
        yield frame


def verify(file, count):
    with av.open(str(file)) as source:
        assert len(source.streams.audio) == 0
        assert source.duration == count * av.time_base // 16
        pts = [f.pts * f.time_base for f in source.decode(video=0)]
        assert pts == [i / 16 for i in range(count)]


with TemporaryDirectory(dir=root / ".cache") as tmp:
    parts = []
    for size in (64, 128):
        path = Path(tmp) / f"{size}.mp4"
        studio.mp4(path, frames(size), 80, size, 36)
        verify(path, 80)
        parts.append(str(path))
    result = Path(tmp) / "combined.mp4"
    studio.mp4(result, studio.clips(parts * 2), 320, 128, 36)
    verify(result, 320)
    print("OK: two resolutions, four clips, 320 distinct timestamps, 20s")

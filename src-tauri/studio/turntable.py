"""Offline orthographic preview of an embedded, textured SaveGLB triangle mesh."""

import io
import json
import math
import struct
from pathlib import Path

_TT_WIDTH, _TT_HEIGHT, _TT_FRAMES = 512, 288, 80
_TT_MAX_FILE = 96 * 1024 * 1024
_TT_MAX_JSON = 1024 * 1024
_TT_MAX_FACES, _TT_MAX_VERTICES = 200_000, 360_000
_TT_BATCH = 256 * 1024
_TT_MAX_FRAGMENTS = 8 * 1024 * 1024
_TT_EXTENSIONS = {"KHR_materials_unlit", "KHR_materials_emissive_strength"}


def _tt_require(condition, message):
    if not condition:
        raise ValueError(message)


def _tt_item(items, index):
    _tt_require(
        isinstance(items, list) and type(index) is int and 0 <= index < len(items)
        and isinstance(items[index], dict),
        "GLB 索引或項目格式無效。",
    )
    return items[index]


def _tt_int(value, low, high):
    _tt_require(type(value) is int and low <= value <= high, "GLB 數值超過允許範圍。")
    return value


def _tt_glb(path):
    with Path(path).open("rb") as stream:
        header = stream.read(12)
        _tt_require(len(header) == 12, "GLB 檔頭不完整。")
        magic, version, total = struct.unpack("<4sII", header)
        _tt_require(magic == b"glTF" and version == 2, "只支援 GLB 2.0。")
        _tt_int(total, 28, _TT_MAX_FILE)
        _tt_require(stream.seek(0, io.SEEK_END) == total, "GLB 檔案長度不符。")
        stream.seek(12)

        def chunk(kind, limit, offset):
            header = stream.read(8)
            _tt_require(len(header) == 8, "GLB 區塊檔頭不完整。")
            size, name = struct.unpack("<I4s", header)
            _tt_require(
                name == kind and size % 4 == 0 and 0 < size <= limit and offset + 8 + size <= total,
                "GLB 區塊格式或大小無效。",
            )
            data = stream.read(size)
            _tt_require(len(data) == size, "GLB 區塊不完整。")
            return data

        text = chunk(b"JSON", min(_TT_MAX_JSON, total - 28), 12)
        _tt_require(stream.tell() <= total - 8, "GLB 缺少內嵌緩衝區。")
        binary = chunk(b"BIN\x00", _TT_MAX_FILE, stream.tell())
        _tt_require(stream.tell() == total, "GLB 含有不支援的額外區塊。")

    try:
        doc = json.loads(text.decode("utf-8"))
    except (ValueError, RecursionError):
        raise ValueError("GLB 的 JSON 格式無效。") from None

    _tt_require(isinstance(doc, dict) and isinstance(doc.get("asset"), dict)
                and doc["asset"].get("version") == "2.0", "GLB 文件格式無效。")
    required = doc.get("extensionsRequired", [])
    _tt_require(isinstance(required, list)
                and all(isinstance(name, str) and name in _TT_EXTENSIONS for name in required),
                "GLB 需要不支援的擴充格式。")
    # URI is never resolved, including data URIs. Only the BIN chunk can supply resources.
    pending = [doc]
    while pending:
        value = pending.pop()
        if isinstance(value, dict):
            _tt_require("uri" not in value, "GLB 不允許 URI 資源，請使用內嵌貼圖。")
            extensions = value.get("extensions", {})
            _tt_require(isinstance(extensions, dict) and extensions.keys() <= _TT_EXTENSIONS,
                        "GLB 含有不支援的擴充格式。")
            pending.extend(value.values())
        elif isinstance(value, list):
            pending.extend(value)

    buffers = doc.get("buffers")
    buffer = _tt_item(buffers, 0)
    _tt_require(len(buffers) == 1, "GLB 必須只有一個內嵌緩衝區。")
    size = _tt_int(buffer.get("byteLength"), 1, len(binary))
    _tt_require(len(binary) - size <= 3, "GLB 緩衝區長度不符。")
    return doc, memoryview(binary)[:size]


def _tt_view(doc, binary, index):
    view = _tt_item(doc.get("bufferViews"), index)
    _tt_require(type(view.get("buffer")) is int and view["buffer"] == 0,
                "GLB 必須使用內嵌緩衝區。")
    start = _tt_int(view.get("byteOffset", 0), 0, len(binary))
    length = _tt_int(view.get("byteLength"), 1, len(binary) - start)
    return view, binary[start:start + length], start


def _tt_accessor(doc, binary, index, field_type, components, formats, maximum):
    import numpy as np

    accessor = _tt_item(doc.get("accessors"), index)
    kind = accessor.get("componentType")
    _tt_require(
        type(kind) is int and kind in formats and accessor.get("type") == field_type
        and "sparse" not in accessor and accessor.get("normalized", False) is False,
        "GLB 頂點或索引格式不支援。",
    )
    count = _tt_int(accessor.get("count"), 1, maximum)
    view, data, start = _tt_view(doc, binary, accessor.get("bufferView"))
    dtype = np.dtype(formats[kind])
    width = dtype.itemsize * components
    stride = _tt_int(view.get("byteStride", width), width, 252)
    offset = _tt_int(accessor.get("byteOffset", 0), 0, len(data))
    _tt_require(
        stride % dtype.itemsize == 0 and offset % dtype.itemsize == 0
        and (start + offset) % dtype.itemsize == 0
        and offset + (count - 1) * stride + width <= len(data),
        "GLB 頂點資料超出緩衝區或未正確對齊。",
    )
    return np.ndarray((count, components), dtype=dtype, buffer=data, offset=offset,
                      strides=(stride, dtype.itemsize))


def _tt_mesh(path):
    import numpy as np
    from PIL import Image

    doc, binary = _tt_glb(path)
    meshes = doc.get("meshes")
    primitives = _tt_item(meshes, 0).get("primitives")
    primitive = _tt_item(primitives, 0)
    _tt_require(len(meshes) == 1 and len(primitives) == 1 and primitive.get("mode", 4) == 4
                and not primitive.get("targets") and not doc.get("skins") and not doc.get("animations"),
                "只支援單一靜態三角網格。")
    nodes = doc.get("nodes")
    node = _tt_item(nodes, 0)
    scenes = doc.get("scenes")
    scene = _tt_item(scenes, doc.get("scene", 0))
    _tt_require(len(nodes) == 1 and node.get("mesh") == 0 and scene.get("nodes") == [0]
                and not (node.keys() & {"matrix", "rotation", "scale", "translation", "children"}),
                "只支援原生 SaveGLB 的單一未變換網格。")

    attrs = primitive.get("attributes")
    _tt_require(isinstance(attrs, dict), "GLB 缺少頂點屬性。")
    floats = {5126: "<f4"}
    points = _tt_accessor(doc, binary, attrs.get("POSITION"), "VEC3", 3, floats, _TT_MAX_VERTICES)
    uv = _tt_accessor(doc, binary, attrs.get("TEXCOORD_0"), "VEC2", 2, floats, _TT_MAX_VERTICES)
    indices = _tt_accessor(doc, binary, primitive.get("indices"), "SCALAR", 1,
                           {5121: "u1", 5123: "<u2", 5125: "<u4"}, _TT_MAX_FACES * 3)
    _tt_require(len(points) == len(uv) and len(indices) % 3 == 0 and int(indices.max()) < len(points)
                and np.isfinite(points).all() and np.isfinite(uv).all()
                and np.abs(uv).max() <= 1_000_000,
                "GLB 頂點、貼圖座標或三角形索引無效。")
    faces = indices.reshape(-1, 3).astype(np.int32)
    uv = uv.astype(np.float32)

    material = _tt_item(doc.get("materials"), primitive.get("material"))
    pbr = material.get("pbrMetallicRoughness")
    _tt_require(isinstance(pbr, dict) and isinstance(pbr.get("baseColorTexture"), dict),
                "GLB 缺少內嵌色彩貼圖。")
    color = pbr["baseColorTexture"]
    _tt_require(color.get("texCoord", 0) == 0, "只支援 TEXCOORD_0 色彩貼圖。")
    texture = _tt_item(doc.get("textures"), color.get("index"))
    images = doc.get("images")
    image = _tt_item(images, texture.get("source"))
    _tt_require(len(images) <= 16, "GLB 內嵌貼圖數量過多。")
    for item in images:
        _tt_require(isinstance(item, dict) and item.get("mimeType") in ("image/png", "image/jpeg"),
                    "GLB 貼圖必須是內嵌 PNG 或 JPEG。")
        _tt_view(doc, binary, item.get("bufferView"))
    _, image_data, _ = _tt_view(doc, binary, image["bufferView"])
    image_format = "PNG" if image["mimeType"] == "image/png" else "JPEG"
    try:
        with Image.open(io.BytesIO(image_data), formats=[image_format]) as embedded:
            width, height = embedded.size
            _tt_require(width <= 4096 and height <= 4096 and getattr(embedded, "n_frames", 1) == 1,
                        "GLB 貼圖須為單張且寬高均不超過 4096。")
            texels = np.asarray(embedded.convert("RGBA"))
    except (OSError, Image.DecompressionBombError):
        raise ValueError("無法讀取 GLB 的內嵌貼圖。") from None

    sampler = _tt_item(doc.get("samplers"), texture["sampler"]) if "sampler" in texture else {}
    wrap = tuple(sampler.get(name, 10497) for name in ("wrapS", "wrapT"))
    _tt_require(all(mode in (10497, 33071, 33648) for mode in wrap), "GLB 貼圖環繞格式不支援。")
    factors = pbr.get("baseColorFactor", [1, 1, 1, 1])
    _tt_require(isinstance(factors, list) and len(factors) == 4
                and all(type(v) in (int, float) and 0 <= v <= 1 for v in factors),
                "GLB 色彩參數無效。")
    alpha = material.get("alphaMode", "OPAQUE")
    cutoff = material.get("alphaCutoff", 0.5)
    _tt_require(alpha in ("OPAQUE", "MASK") and type(cutoff) in (int, float) and 0 <= cutoff <= 1,
                "GLB 透明材質格式不支援。")
    return points, faces, uv, texels, wrap, factors, cutoff if alpha == "MASK" else None


def _tt_axis(coordinate, size, mode):
    import numpy as np

    # glTF v=0 is the top image row. Use pixel-center sampling for linear filtering.
    coordinate = coordinate.astype(np.float64)
    if mode == 10497:
        coordinate %= 1.0
    elif mode == 33648:
        coordinate = 1.0 - np.abs(coordinate % 2.0 - 1.0)
    else:
        coordinate = np.clip(coordinate, 0.0, 1.0)
    position = coordinate * size - 0.5
    first = np.floor(position).astype(np.int32)
    weight = (position - first).astype(np.float32)[:, None]
    if mode == 10497:
        return first % size, (first + 1) % size, weight
    return first.clip(0, size - 1), (first + 1).clip(0, size - 1), weight


def _tt_texture(uv, texels, wrap):
    height, width = texels.shape[:2]
    x, x2, u = _tt_axis(uv[:, 0], width, wrap[0])
    y, y2, v = _tt_axis(uv[:, 1], height, wrap[1])
    top = texels[y, x] * (1 - u) + texels[y, x2] * u
    bottom = texels[y2, x] * (1 - u) + texels[y2, x2] * u
    return top * (1 - v) + bottom * v


def _tt_frame(points, faces, uv, normals, rotation, texels, wrap, factors, cutoff):
    import numpy as np

    camera = points @ rotation.T
    screen = camera[:, :2] * (1, -1) + (_TT_WIDTH / 2, _TT_HEIGHT / 2)
    corners = screen[faces].astype(np.float32)
    edges = corners[:, 1:] - corners[:, :1]
    dx, dy = edges[:, :, 0].T, edges[:, :, 1].T
    area = dx[0] * dy[1] - dy[0] * dx[1]

    low = np.floor(corners.min(axis=1)).astype(np.int32).clip((0, 0), (_TT_WIDTH, _TT_HEIGHT))
    high = np.ceil(corners.max(axis=1)).astype(np.int32).clip((0, 0), (_TT_WIDTH, _TT_HEIGHT))
    spans = high - low
    pixels = spans[:, 0] * spans[:, 1]
    visible = np.flatnonzero((pixels > 0) & (np.abs(area) > 1e-7))
    offsets = np.concatenate(([0], np.cumsum(pixels[visible], dtype=np.int64)))
    _tt_require(offsets[-1] <= _TT_MAX_FRAGMENTS, "網格重疊過多，請先簡化模型。")

    view_normals = normals @ rotation.T
    view_normals[view_normals[:, 2] < 0] *= -1
    light = np.array([-0.35, 0.6, 0.72], dtype=np.float32)
    diffuse = 0.52 + 0.48 * (view_normals @ light).clip(0.0, 1.0)
    zbuffer = np.full(_TT_WIDTH * _TT_HEIGHT, -np.inf, dtype=np.float32)
    rgb = np.empty((_TT_WIDTH * _TT_HEIGHT, 3), dtype=np.uint8)
    rgb[:] = (28, 34, 44)
    start = 0
    while start < len(visible):
        end = np.searchsorted(offsets, offsets[start] + _TT_BATCH, side="right") - 1
        group = visible[start:end]
        face = np.repeat(group, pixels[group])
        cell = (np.arange(offsets[start], offsets[end]) - np.repeat(offsets[start:end], pixels[group]))
        x = low[face, 0] + cell % spans[face, 0]
        y = low[face, 1] + cell // spans[face, 0]
        start = end

        px = x.astype(np.float32) + 0.5 - corners[face, 0, 0]
        py = y.astype(np.float32) + 0.5 - corners[face, 0, 1]
        b = (px * dy[1, face] - py * dx[1, face]) / area[face]
        c = (py * dx[0, face] - px * dy[0, face]) / area[face]
        a = 1 - b - c
        inside = (a >= -1e-5) & (b >= -1e-5) & (c >= -1e-5)
        face = face[inside]
        weights = np.column_stack((a[inside], b[inside], c[inside]))
        vertices = faces[face]
        depth = (camera[vertices, 2] * weights).sum(axis=1)
        pixel = y[inside] * _TT_WIDTH + x[inside]
        closer = depth > zbuffer[pixel]
        face, weights, vertices, depth, pixel = (v[closer] for v in (face, weights, vertices, depth, pixel))
        if not len(pixel):
            continue

        # Alpha-cutout fragments must be discarded before resolving visibility.
        if cutoff is not None:
            samples = _tt_texture((uv[vertices] * weights[:, :, None]).sum(axis=1), texels, wrap)
            solid = samples[:, 3] * factors[3] >= cutoff * 255
            face, weights, vertices, depth, pixel, samples = (
                v[solid] for v in (face, weights, vertices, depth, pixel, samples)
            )
            if not len(pixel):
                continue
        order = np.lexsort((-depth, pixel))
        first = np.r_[True, pixel[order][1:] != pixel[order][:-1]]
        hit = order[first]
        if cutoff is None:
            samples = _tt_texture((uv[vertices[hit]] * weights[hit, :, None]).sum(axis=1), texels, wrap)
        else:
            samples = samples[hit]
        color = samples[:, :3] * np.asarray(factors[:3], dtype=np.float32) ** (1 / 2.2)
        rgb[pixel[hit]] = (color * diffuse[face[hit], None]).clip(0, 255).astype(np.uint8)
        zbuffer[pixel[hit]] = depth[hit]
    return rgb.reshape(_TT_HEIGHT, _TT_WIDTH, 3)


def frames_glb(path):
    """Yield 80 RGB PyAV frames for a full Y-axis orbit."""
    import av
    import numpy as np

    points, faces, uv, texels, wrap, factors, cutoff = _tt_mesh(path)
    # Fit a single bounding sphere for the full turn. Float64 prevents overflow
    # with extreme but finite glTF coordinates.
    points = points.astype(np.float64)
    points -= (points.min(axis=0) + points.max(axis=0)) * 0.5
    radius = float(np.linalg.norm(points, axis=1).max())
    _tt_require(radius > 0, "GLB 網格沒有可顯示的範圍。")
    points = (points / radius * (_TT_HEIGHT * 0.42)).astype(np.float32)
    triangles = points[faces]
    normals = np.cross(triangles[:, 1] - triangles[:, 0], triangles[:, 2] - triangles[:, 0])
    lengths = np.linalg.norm(normals, axis=1)
    valid = lengths > 1e-8
    _tt_require(valid.any(), "GLB 沒有可顯示的三角形。")
    faces = faces[valid]
    normals = normals[valid] / lengths[valid, None]
    del triangles

    pitch = math.radians(12)
    elevation = np.array([[1, 0, 0], [0, math.cos(pitch), -math.sin(pitch)],
                          [0, math.sin(pitch), math.cos(pitch)]], dtype=np.float32)
    for frame in range(_TT_FRAMES):
        yaw = 2 * math.pi * frame / _TT_FRAMES
        rotation = np.array([[math.cos(yaw), 0, math.sin(yaw)], [0, 1, 0],
                             [-math.sin(yaw), 0, math.cos(yaw)]], dtype=np.float32)
        rgb = _tt_frame(points, faces, uv, normals, elevation @ rotation, texels, wrap, factors, cutoff)
        yield av.VideoFrame.from_ndarray(rgb, format="rgb24")

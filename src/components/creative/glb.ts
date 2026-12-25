type RecordValue = Record<string, unknown>
type Color = [number, number, number, number]
type Geometry = {
  positions: Float32Array<ArrayBuffer>
  uv?: Float32Array<ArrayBuffer>
  indices?: Uint32Array<ArrayBuffer>
  color: Color
  image?: number
}

export const maxGlbBytes = 128 * 1024 * 1024
export const maxTextureSize = 4096
const maxVertices = 1_000_000
const maxIndices = 3_000_000
const maxPrimitives = 128
const maxImagePixels = 32 * 1024 * 1024

function requireGlb(condition: unknown, message = 'GLB 檔案結構不完整或格式不受支援。'): asserts condition {
  if (!condition) throw new Error(message)
}

function record(value: unknown): RecordValue {
  requireGlb(value && typeof value === 'object' && !Array.isArray(value))
  return value as RecordValue
}

function list(value: unknown): unknown[] {
  requireGlb(Array.isArray(value))
  return value
}

function integer(value: unknown, min: number, max: number): number {
  requireGlb(typeof value === 'number' && Number.isSafeInteger(value) && value >= min && value <= max)
  return value
}

function entry(collection: unknown, index: unknown): RecordValue {
  const entries = list(collection)
  return record(entries[integer(index, 0, entries.length - 1)])
}

function unpack(bytes: ArrayBuffer) {
  requireGlb(bytes.byteLength >= 28 && bytes.byteLength <= maxGlbBytes, 'GLB 檔案大小不在預覽範圍內。')
  const view = new DataView(bytes)
  requireGlb(view.getUint32(0, true) === 0x46546c67 && view.getUint32(4, true) === 2
    && view.getUint32(8, true) === view.byteLength, '這個檔案不是有效的 GLB 2.0。')

  const jsonLength = view.getUint32(12, true)
  const binHeader = 20 + jsonLength
  requireGlb(view.getUint32(16, true) === 0x4e4f534a && jsonLength % 4 === 0
    && jsonLength > 0 && jsonLength <= 4 * 1024 * 1024 && binHeader + 8 <= view.byteLength)
  const binLength = view.getUint32(binHeader, true)
  requireGlb(view.getUint32(binHeader + 4, true) === 0x004e4942 && binLength % 4 === 0
    && binHeader + 8 + binLength === view.byteLength)
  let json: unknown
  try {
    json = JSON.parse(new TextDecoder('utf-8', { fatal: true }).decode(new Uint8Array(bytes, 20, jsonLength)))
  } catch {
    throw new Error('無法讀取 GLB 的模型資訊。')
  }
  const root = record(json)
  requireGlb(record(root.asset).version === '2.0' && list(root.extensionsRequired ?? []).length === 0)
  requireGlb(list(root.buffers).length === 1)
  const buffer = entry(root.buffers, 0)
  requireGlb(buffer.uri === undefined, 'GLB 預覽只接受內嵌資料。')
  const length = integer(buffer.byteLength, Math.max(1, binLength - 3), binLength)
  const images = list(root.images ?? [])
  requireGlb(images.every(image => record(image).uri === undefined), 'GLB 預覽只接受內嵌圖片。')
  return { root, binary: new DataView(bytes, binHeader + 8, length) }
}

function embeddedImage(view: DataView, mime: unknown) {
  // Read dimensions before handing compressed bytes to the browser decoder.
  if (mime === 'image/png') {
    requireGlb(view.byteLength >= 33 && view.getUint32(0) === 0x89504e47 && view.getUint32(4) === 0x0d0a1a0a
      && view.getUint32(8) === 13 && view.getUint32(12) === 0x49484452, '內嵌 PNG 圖片無效。')
    return [view.getUint32(16), view.getUint32(20)]
  }
  if (mime === 'image/jpeg' && view.byteLength >= 4 && view.getUint16(0) === 0xffd8) {
    let offset = 2
    while (offset + 3 < view.byteLength && view.getUint8(offset++) === 0xff) {
      while (offset < view.byteLength && view.getUint8(offset) === 0xff) offset++
      if (offset + 2 >= view.byteLength) break
      const marker = view.getUint8(offset++)
      const length = view.getUint16(offset)
      if (marker === 0xda || marker === 0xd9 || length < 2 || offset + length > view.byteLength) break
      if ([0xc0, 0xc1, 0xc2].includes(marker) && length >= 8) {
        return [view.getUint16(offset + 5), view.getUint16(offset + 3)]
      }
      offset += length
    }
  }
  throw new Error('內嵌貼圖須為有效的 PNG 或 JPEG 圖片。')
}

export function parseGlb(bytes: ArrayBuffer) {
  const { root, binary } = unpack(bytes)
  const geometry: Geometry[] = []
  const images = new Map<number, Blob>()
  let imagePixels = 0
  let vertices = 0
  let indices = 0

  function bufferView(index: unknown) {
    const view = entry(root.bufferViews, index)
    requireGlb(view.buffer === 0)
    const start = integer(view.byteOffset ?? 0, 0, binary.byteLength)
    const length = integer(view.byteLength, 1, binary.byteLength - start)
    return { view, data: new DataView(bytes, binary.byteOffset + start, length) }
  }

  function readAccessor(index: unknown, type: string, components: number, limit: number) {
    const accessor = entry(root.accessors, index)
    requireGlb(accessor.type === type && accessor.sparse === undefined && accessor.normalized !== true)
    const componentType = accessor.componentType
    const componentBytes = type !== 'SCALAR' && componentType === 5126 ? 4
      : type === 'SCALAR' && componentType === 5125 ? 4
        : type === 'SCALAR' && componentType === 5123 ? 2
          : type === 'SCALAR' && componentType === 5121 ? 1 : 0
    requireGlb(componentBytes > 0)
    const { view, data } = bufferView(accessor.bufferView)
    const packed = componentBytes * components
    const stride = integer(view.byteStride ?? packed, packed, 252)
    const count = integer(accessor.count, 1, limit)
    const start = integer(accessor.byteOffset ?? 0, 0, data.byteLength)
    requireGlb(start + (count - 1) * stride + packed <= data.byteLength)
    return { componentBytes, data, count, start, stride }
  }

  function floats(index: unknown, components: number, limit: number) {
    const { data, count, start, stride } = readAccessor(index, `VEC${components}`, components, limit)
    const values = new Float32Array(count * components)
    for (let i = 0; i < count; i++) {
      for (let c = 0; c < components; c++) {
        const value = data.getFloat32(start + i * stride + c * 4, true)
        requireGlb(Number.isFinite(value) && Math.abs(value) <= 1e12, 'GLB 含無效的頂點座標。')
        values[i * components + c] = value
      }
    }
    return values
  }

  function loadImage(texture: RecordValue) {
    requireGlb((texture.texCoord ?? 0) === 0)
    const textureRecord = entry(root.textures, texture.index)
    const imageIndex = integer(textureRecord.source, 0, list(root.images).length - 1)
    if (images.has(imageIndex)) return imageIndex
    const image = entry(root.images, imageIndex)
    const { data } = bufferView(image.bufferView)
    const [width, height] = embeddedImage(data, image.mimeType)
    imagePixels += width * height
    requireGlb(width > 0 && height > 0 && width <= maxTextureSize && height <= maxTextureSize
      && imagePixels <= maxImagePixels, 'GLB 貼圖尺寸超出預覽上限。')
    images.set(imageIndex, new Blob([new Uint8Array(bytes, data.byteOffset, data.byteLength)], { type: image.mimeType as string }))
    return imageIndex
  }

  function addPrimitive(primitive: RecordValue) {
    requireGlb((primitive.mode ?? 4) === 4 && geometry.length < maxPrimitives, 'GLB 預覽只支援三角網格。')
    const attributes = record(primitive.attributes)
    const positions = floats(attributes.POSITION, 3, maxVertices - vertices)
    const count = positions.length / 3
    vertices += count
    let elements: Uint32Array<ArrayBuffer> | undefined
    if (primitive.indices !== undefined) {
      const { data, count: size, componentBytes, start, stride } = readAccessor(primitive.indices, 'SCALAR', 1, maxIndices - indices)
      requireGlb(size % 3 === 0)
      indices += size
      elements = new Uint32Array(size)
      for (let i = 0; i < size; i++) {
        const offset = start + i * stride
        const index = componentBytes === 4 ? data.getUint32(offset, true)
          : componentBytes === 2 ? data.getUint16(offset, true) : data.getUint8(offset)
        requireGlb(index < count, 'GLB 的三角形索引超出頂點範圍。')
        elements[i] = index
      }
    } else {
      requireGlb(count % 3 === 0)
    }
    const material = primitive.material === undefined ? {} : entry(root.materials, primitive.material)
    const pbr = record(material.pbrMetallicRoughness ?? {})
    const rgba = list(pbr.baseColorFactor ?? [1, 1, 1, 1])
    requireGlb(rgba.length === 4 && rgba.every(channel => typeof channel === 'number' && channel >= 0 && channel <= 1))
    const image = pbr.baseColorTexture === undefined ? undefined : loadImage(record(pbr.baseColorTexture))
    const uv = image === undefined ? undefined : floats(attributes.TEXCOORD_0, 2, count)
    requireGlb(!uv || uv.length === count * 2)
    geometry.push({ positions, indices: elements, uv, color: rgba as Color, image })
  }

  const scene = entry(root.scenes, root.scene ?? 0)
  const visited = new Set<unknown>()
  const pending = [...list(scene.nodes)]
  while (pending.length) {
    const index = pending.pop()
    requireGlb(!visited.has(index) && visited.size < 1024)
    visited.add(index)
    const node = entry(root.nodes, index)
    requireGlb(node.matrix === undefined && node.translation === undefined && node.rotation === undefined
      && node.scale === undefined && node.skin === undefined, 'GLB 含目前預覽不支援的節點變形。')
    if (node.mesh !== undefined) {
      const mesh = entry(root.meshes, node.mesh)
      for (const primitive of list(mesh.primitives)) addPrimitive(record(primitive))
    }
    const children = list(node.children ?? [])
    requireGlb(children.length + pending.length + visited.size <= 1024)
    pending.push(...children)
  }
  requireGlb(geometry.length > 0, 'GLB 場景沒有可預覽的三角網格。')

  const min = [Infinity, Infinity, Infinity]
  const max = [-Infinity, -Infinity, -Infinity]
  for (const { positions } of geometry) {
    positions.forEach((value, index) => {
      const axis = index % 3
      min[axis] = Math.min(min[axis], value)
      max[axis] = Math.max(max[axis], value)
    })
  }
  const center = min.map((value, axis) => (value + max[axis]) / 2)
  const radius = Math.hypot(...max.map((value, axis) => value - center[axis]))
  requireGlb(radius > 0, 'GLB 網格沒有可預覽的大小。')
  for (const { positions } of geometry) {
    positions.forEach((value, index) => {
      positions[index] = (value - center[index % 3]) / radius
    })
  }
  return { geometry, images }
}

<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { ArrowDown, ArrowLeft, ArrowRight, ArrowUp, Minus, Plus, RotateCcw } from 'lucide-vue-next'
import { maxGlbBytes, maxTextureSize, parseGlb } from './glb'

const props = defineProps<{ src: string }>()
const frame = ref<HTMLDivElement>()
const canvas = ref<HTMLCanvasElement>()
const state = ref<'loading' | 'ready' | 'error'>('loading')
const message = ref('')
const dragging = ref(false)
const zoom = ref(1)
const minZoom = 0.45
const maxZoom = 3.2
let yaw = -0.5
let pitch = 0.24
let drag: { id: number; x: number; y: number } | undefined
let observer: ResizeObserver | undefined
let controller: AbortController | undefined
let release: (() => void) | undefined
let render: (() => void) | undefined
let raf = 0
let contextLost = false

const vertexSource = `#version 300 es
layout(location=0) in vec3 position;
layout(location=1) in vec2 texCoord;
uniform vec2 angle;
uniform vec2 screenScale;
out vec3 viewPosition;
out vec2 uv;
void main() {
  float cy = cos(angle.x), sy = sin(angle.x), cx = cos(angle.y), sx = sin(angle.y);
  vec3 rotated = vec3(cy*position.x + sy*position.z, position.y, -sy*position.x + cy*position.z);
  viewPosition = vec3(rotated.x, cx*rotated.y - sx*rotated.z, sx*rotated.y + cx*rotated.z);
  uv = texCoord;
  gl_Position = vec4(viewPosition.xy * screenScale, -0.5 * viewPosition.z, 1.0);
}`

const fragmentSource = `#version 300 es
precision highp float;
in vec3 viewPosition;
in vec2 uv;
uniform vec4 color;
uniform sampler2D baseColor;
uniform bool textured;
out vec4 pixel;
void main() {
  vec3 surface = color.rgb * (textured ? texture(baseColor, uv).rgb : vec3(0.63, 0.66, 0.75));
  vec3 normal = normalize(cross(dFdx(viewPosition), dFdy(viewPosition)));
  float key = max(dot(normal, normalize(vec3(-0.35, 0.65, 1.0))), 0.0);
  float fill = max(dot(normal, normalize(vec3(0.7, -0.3, 0.45))), 0.0);
  pixel = vec4(pow(clamp(surface * (0.47 + 0.43 * key + 0.18 * fill), 0.0, 1.0), vec3(1.0/2.2)), 1.0);
}`

function required<T>(resource: T | null): T {
  if (resource === null) throw new Error('無法配置 3D 預覽資源。')
  return resource
}

function scheduleDraw() {
  if (raf || !render) return
  raf = requestAnimationFrame(() => {
    raf = 0
    render?.()
  })
}

function stop() {
  controller?.abort()
  controller = undefined
  if (raf) cancelAnimationFrame(raf)
  raf = 0
  render = undefined
  release?.()
  release = undefined
  if (drag && canvas.value?.hasPointerCapture(drag.id)) canvas.value.releasePointerCapture(drag.id)
  drag = undefined
  dragging.value = false
}

function reset() {
  yaw = -0.5
  pitch = 0.24
  zoom.value = 1
  scheduleDraw()
}

function rotate(x: number, y: number) {
  yaw = (yaw + x) % (Math.PI * 2)
  pitch = Math.max(-Math.PI / 2, Math.min(Math.PI / 2, pitch + y))
  scheduleDraw()
}

function magnify(factor: number) {
  zoom.value = Math.max(minZoom, Math.min(maxZoom, zoom.value * factor))
  scheduleDraw()
}

async function load() {
  stop()
  const target = canvas.value
  if (!target || contextLost) return

  state.value = 'loading'
  message.value = '正在準備 3D 預覽…'
  reset()
  const pending = new AbortController()
  controller = pending
  const { signal } = pending
  const resources: (() => void)[] = []
  release = () => {
    for (const dispose of resources.reverse()) dispose()
    resources.length = 0
  }

  try {
    const context = target.getContext('webgl2', { alpha: true, antialias: true })
    if (!context) throw new Error('此裝置目前無法使用 WebGL2 3D 預覽。')
    const gl = context
    resources.push(() => {
      gl.useProgram(null)
      gl.bindVertexArray(null)
      gl.bindBuffer(gl.ARRAY_BUFFER, null)
      gl.bindTexture(gl.TEXTURE_2D, null)
    })
    gl.clearColor(0, 0, 0, 0)
    gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT)

    if (!props.src.startsWith('blob:')) throw new Error('3D 預覽只能讀取本機產生的 GLB。')
    const response = await fetch(props.src, { signal, redirect: 'error', credentials: 'omit' })
    if (!response.ok) throw new Error('無法讀取本機 GLB。')
    if (Number(response.headers.get('content-length')) > maxGlbBytes) throw new Error('GLB 檔案超出預覽大小上限。')
    const blob = await response.blob()
    if (blob.size > maxGlbBytes) throw new Error('GLB 檔案超出預覽大小上限。')
    const bytes = await blob.arrayBuffer()
    if (signal.aborted) return
    const { geometry, images } = parseGlb(bytes)

    function compile(type: number, source: string) {
      const shader = required(gl.createShader(type))
      resources.push(() => gl.deleteShader(shader))
      gl.shaderSource(shader, source)
      gl.compileShader(shader)
      if (!gl.getShaderParameter(shader, gl.COMPILE_STATUS)) throw new Error('無法建立 3D 預覽著色器。')
      return shader
    }
    const program = required(gl.createProgram())
    resources.push(() => gl.deleteProgram(program))
    gl.attachShader(program, compile(gl.VERTEX_SHADER, vertexSource))
    gl.attachShader(program, compile(gl.FRAGMENT_SHADER, fragmentSource))
    gl.linkProgram(program)
    if (!gl.getProgramParameter(program, gl.LINK_STATUS)) throw new Error('無法啟用 3D 預覽著色器。')
    const angle = gl.getUniformLocation(program, 'angle')
    const screenScale = gl.getUniformLocation(program, 'screenScale')
    const color = gl.getUniformLocation(program, 'color')
    const textured = gl.getUniformLocation(program, 'textured')

    const textures = new Map<number, WebGLTexture>()
    const textureLimit = Math.min(maxTextureSize, gl.getParameter(gl.MAX_TEXTURE_SIZE) as number)
    for (const [index, image] of images) {
      const bitmap = await createImageBitmap(image, { colorSpaceConversion: 'none', premultiplyAlpha: 'none', imageOrientation: 'none' })
      try {
        if (signal.aborted) return
        if (bitmap.width > textureLimit || bitmap.height > textureLimit) throw new Error('貼圖尺寸超過這台裝置的預覽上限。')
        const texture = required(gl.createTexture())
        resources.push(() => gl.deleteTexture(texture))
        gl.activeTexture(gl.TEXTURE0)
        gl.bindTexture(gl.TEXTURE_2D, texture)
        gl.texImage2D(gl.TEXTURE_2D, 0, gl.SRGB8_ALPHA8, gl.RGBA, gl.UNSIGNED_BYTE, bitmap)
        gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR_MIPMAP_LINEAR)
        gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR)
        gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE)
        gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE)
        gl.generateMipmap(gl.TEXTURE_2D)
        textures.set(index, texture)
      } finally {
        bitmap.close()
      }
    }

    const objects = geometry.map(part => {
      const vao = required(gl.createVertexArray())
      resources.push(() => gl.deleteVertexArray(vao))
      gl.bindVertexArray(vao)
      function upload(kind: number, data: Float32Array<ArrayBuffer> | Uint32Array<ArrayBuffer>) {
        const buffer = required(gl.createBuffer())
        resources.push(() => gl.deleteBuffer(buffer))
        gl.bindBuffer(kind, buffer)
        gl.bufferData(kind, data, gl.STATIC_DRAW)
      }
      upload(gl.ARRAY_BUFFER, part.positions)
      gl.enableVertexAttribArray(0)
      gl.vertexAttribPointer(0, 3, gl.FLOAT, false, 0, 0)
      if (part.uv) {
        upload(gl.ARRAY_BUFFER, part.uv)
        gl.enableVertexAttribArray(1)
        gl.vertexAttribPointer(1, 2, gl.FLOAT, false, 0, 0)
      }
      if (part.indices) upload(gl.ELEMENT_ARRAY_BUFFER, part.indices)
      const texture = part.image === undefined ? undefined : textures.get(part.image)
      return { vao, texture, color: part.color, indexed: !!part.indices, count: part.indices?.length ?? part.positions.length / 3 }
    })
    gl.bindVertexArray(null)
    // Keep the untextured branch complete on drivers that validate every active sampler.
    const fallback = required(gl.createTexture())
    resources.push(() => gl.deleteTexture(fallback))
    gl.activeTexture(gl.TEXTURE0)
    gl.bindTexture(gl.TEXTURE_2D, fallback)
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, 1, 1, 0, gl.RGBA, gl.UNSIGNED_BYTE, new Uint8Array([255, 255, 255, 255]))
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR)
    if (gl.getError() !== gl.NO_ERROR) throw new Error('無法將 GLB 網格或貼圖載入顯示卡。')

    render = () => {
      const width = target.clientWidth
      const height = target.clientHeight
      if (width === 0 || height === 0) return
      const resolution = Math.min(devicePixelRatio || 1, 2, 2048 / width, 2048 / height)
      const pixelWidth = Math.max(1, Math.round(width * resolution))
      const pixelHeight = Math.max(1, Math.round(height * resolution))
      if (target.width !== pixelWidth) target.width = pixelWidth
      if (target.height !== pixelHeight) target.height = pixelHeight
      const scale = 0.84 * zoom.value
      const side = Math.min(width, height)
      gl.viewport(0, 0, pixelWidth, pixelHeight)
      gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT)
      gl.enable(gl.DEPTH_TEST)
      gl.useProgram(program)
      gl.uniform2f(angle, yaw, pitch)
      gl.uniform2f(screenScale, scale * side / width, scale * side / height)
      for (const part of objects) {
        gl.bindVertexArray(part.vao)
        gl.uniform4fv(color, part.color)
        gl.uniform1i(textured, Number(!!part.texture))
        gl.bindTexture(gl.TEXTURE_2D, part.texture ?? fallback)
        if (part.indexed) gl.drawElements(gl.TRIANGLES, part.count, gl.UNSIGNED_INT, 0)
        else gl.drawArrays(gl.TRIANGLES, 0, part.count)
      }
      gl.bindVertexArray(null)
    }
    state.value = 'ready'
    scheduleDraw()
  } catch (error) {
    if (signal.aborted) return
    stop()
    state.value = 'error'
    message.value = error instanceof Error && error.name === 'Error' ? error.message : '無法載入這個 GLB 的 3D 預覽。'
  }
}

function beginDrag(event: PointerEvent) {
  if (state.value !== 'ready' || drag || event.button !== 0) return
  canvas.value?.setPointerCapture(event.pointerId)
  drag = { id: event.pointerId, x: event.clientX, y: event.clientY }
  dragging.value = true
}

function moveDrag(event: PointerEvent) {
  if (drag?.id !== event.pointerId) return
  rotate((event.clientX - drag.x) * 0.012, (event.clientY - drag.y) * 0.012)
  drag.x = event.clientX
  drag.y = event.clientY
}

function endDrag(event: PointerEvent) {
  if (drag?.id !== event.pointerId) return
  drag = undefined
  dragging.value = false
}

function wheel(event: WheelEvent) {
  if (state.value !== 'ready' || !event.deltaY || event.ctrlKey) return
  event.preventDefault()
  const delta = event.deltaY * (event.deltaMode === 1 ? 16 : event.deltaMode === 2 ? 160 : 1)
  magnify(Math.exp(-Math.max(-180, Math.min(180, delta)) * 0.002))
}

function onKey(event: KeyboardEvent) {
  if (state.value !== 'ready') return
  switch (event.key) {
    case 'ArrowLeft': rotate(-0.2, 0); break
    case 'ArrowRight': rotate(0.2, 0); break
    case 'ArrowUp': rotate(0, -0.2); break
    case 'ArrowDown': rotate(0, 0.2); break
    case '+': case '=': magnify(1.2); break
    case '-': magnify(1 / 1.2); break
    case 'Home': reset(); break
    default: return
  }
  event.preventDefault()
}

function onContextLost(event: Event) {
  event.preventDefault()
  contextLost = true
  stop()
  state.value = 'error'
  message.value = '顯示卡暫時中斷 3D 預覽，恢復後會重新載入。'
}

function onContextRestored() {
  contextLost = false
  void load()
}

onMounted(() => {
  observer = new ResizeObserver(scheduleDraw)
  if (frame.value) observer.observe(frame.value)
  canvas.value?.addEventListener('wheel', wheel, { passive: false })
  void load()
})
watch(() => props.src, () => { void load() })
onBeforeUnmount(() => {
  canvas.value?.removeEventListener('wheel', wheel)
  observer?.disconnect()
  stop()
})
</script>

<template>
  <div ref="frame" class="mesh-view">
    <canvas ref="canvas" :class="{ ready: state === 'ready', dragging }" :tabindex="state === 'ready' ? 0 : -1"
      aria-label="3D 模型預覽。拖曳或用方向鍵旋轉，使用滾輪或加減鍵縮放。"
      @pointerdown="beginDrag" @pointermove="moveDrag" @pointerup="endDrag" @pointercancel="endDrag"
      @lostpointercapture="endDrag" @keydown="onKey"
      @webglcontextlost="onContextLost" @webglcontextrestored="onContextRestored" />
    <div v-if="state !== 'ready'" class="mesh-status" role="status">{{ message }}</div>
    <div v-else class="mesh-controls" role="group" aria-label="3D 預覽控制">
      <button type="button" title="向左旋轉" aria-label="向左旋轉" @click="rotate(-0.2, 0)"><ArrowLeft /></button>
      <button type="button" title="向右旋轉" aria-label="向右旋轉" @click="rotate(0.2, 0)"><ArrowRight /></button>
      <button type="button" title="向上旋轉" aria-label="向上旋轉" @click="rotate(0, -0.2)"><ArrowUp /></button>
      <button type="button" title="向下旋轉" aria-label="向下旋轉" @click="rotate(0, 0.2)"><ArrowDown /></button>
      <button type="button" title="縮小" aria-label="縮小" :disabled="zoom <= minZoom" @click="magnify(1 / 1.2)"><Minus /></button>
      <button type="button" title="放大" aria-label="放大" :disabled="zoom >= maxZoom" @click="magnify(1.2)"><Plus /></button>
      <button type="button" title="重設視角" aria-label="重設視角" @click="reset"><RotateCcw /></button>
    </div>
  </div>
</template>

<style scoped>
.mesh-view {
  position: relative;
  width: 100%;
  height: 100%;
  min-width: 0;
  min-height: 148px;
  overflow: hidden;
  border-radius: 9px;
  background: radial-gradient(ellipse at 50% 39%, #272a37, #12141b 75%);
}
canvas { display: block; width: 100%; height: 100%; position: absolute; inset: 0; visibility: hidden; }
canvas.ready { visibility: visible; cursor: grab; touch-action: none; }
canvas.dragging { cursor: grabbing; }
canvas:focus-visible { outline: 2px solid var(--primary); outline-offset: -2px; }
.mesh-status { position: absolute; inset: 0; display: grid; place-items: center; padding: 12px; color: var(--muted); text-align: center; }
.mesh-controls {
  position: absolute;
  bottom: 8px;
  left: 50%;
  transform: translateX(-50%);
  display: flex;
  justify-content: center;
  flex-wrap: wrap;
  gap: 2px;
  width: max-content;
  max-width: calc(100% - 16px);
  padding: 3px;
  border: 1px solid var(--border);
  border-radius: 8px;
  background: #191b23eb;
}
.mesh-controls button { display: grid; place-items: center; width: 28px; height: 28px; border-radius: 5px; color: #ced1e1; }
.mesh-controls button:hover:not(:disabled) { color: white; background: #333047; }
.mesh-controls button:disabled { opacity: 0.42; }
.mesh-controls :deep(svg) { width: 15px; height: 15px; }
</style>

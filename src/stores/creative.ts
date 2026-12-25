import { computed, ref, shallowRef } from 'vue'
import { defineStore } from 'pinia'
import { invoke, isTauri } from '@tauri-apps/api/core'

export type CreativeKind = 'image' | 'edit' | 'video' | 'join' | 'mesh' | 'turntable'
export type CreativeJob = {
  id: string; kind: CreativeKind | 'import'; prompt: string; seed: number; width: number; height: number
  inputs: string[]; model: string; steps: number; status: 'queued' | 'running' | 'done' | 'cancelled' | 'failed' | 'interrupted'
  percent: number; stage: string; error: string; seconds: number; created: number; bytes: number; ext: string; faces?: number
}
export type CreativeRequest = Pick<CreativeJob, 'prompt' | 'seed' | 'width' | 'height' | 'inputs'> & { kind: CreativeKind; count: number }
export type CreativeInstall = {
  ready: boolean; items: { id: string; url: string; size: number; path: string; license: string; present: boolean }[]
  root: string; models: string; problem: string; environment?: string | null; retained?: string | null
}
type CreativeStatus = {
  install: CreativeInstall; jobs: CreativeJob[]; folder: string; warning: string
  maintenance: { active: boolean; percent: number; stage: string; error: string }
}

export const creativeNames: Record<CreativeJob['kind'], string> = {
  image: '文字生圖', edit: '修改圖片', video: '圖片轉影片', join: '接片', mesh: '圖片轉 3D', turntable: '3D 轉台影片', import: '匯入圖片',
}
export const creativeStates: Record<CreativeJob['status'], string> = {
  queued: '排隊中', running: '執行中', done: '已完成', cancelled: '已取消', failed: '失敗', interrupted: '已中斷',
}
export function creativeError(cause: unknown, fallback: string) {
  const message = cause instanceof Error ? cause.message : cause
  return typeof message === 'string' && message.trim() ? message : fallback
}
export function creativeSize(bytes: number) {
  if (!Number.isFinite(bytes) || bytes < 0) return '無法取得'
  const unit = bytes >= 1e9 ? 'GB' : bytes >= 1e6 ? 'MB' : bytes >= 1e3 ? 'KB' : 'B'
  const amount = bytes / { GB: 1e9, MB: 1e6, KB: 1e3, B: 1 }[unit]
  return `${amount.toLocaleString('zh-TW', { maximumFractionDigits: 2 })} ${unit}`
}
export function creativeMediaType(ext: string) {
  switch (ext.toLowerCase()) {
    case 'png': return 'image/png'
    case 'jpg': case 'jpeg': return 'image/jpeg'
    case 'webp': return 'image/webp'
    case 'mp4': return 'video/mp4'
    case 'webm': return 'video/webm'
    case 'glb': return 'model/gltf-binary'
    default: return ''
  }
}

export const useCreative = defineStore('creative', () => {
  const status = shallowRef<CreativeStatus>()
  const statusError = ref('')
  const error = ref('')
  const pending = ref(false)
  const queue = computed(() => status.value?.jobs.filter(job => job.status === 'running' || job.status === 'queued') ?? [])
  let currentRead: Promise<void> | undefined
  let timer: ReturnType<typeof setInterval> | undefined

  async function read() {
    try {
      status.value = await invoke<CreativeStatus>('studio_status')
      statusError.value = ''
    } catch (cause) { statusError.value = creativeError(cause, '無法取得創作工作室狀態。') }
  }
  function refresh() {
    currentRead ??= read().finally(() => { currentRead = undefined })
    return currentRead
  }
  function monitor() {
    if (timer !== undefined) return
    if (!isTauri()) { statusError.value = '請在桌面應用程式中使用創作工作室。'; return }
    void refresh()
    timer = setInterval(() => { void refresh() }, 1000)
  }
  function dispose() { clearInterval(timer); timer = undefined }

  async function run<T>(action: () => Promise<T>, fallback: string, refreshAfter = true) {
    if (pending.value) return
    pending.value = true
    error.value = ''
    try { return await action() }
    catch (cause) { error.value = creativeError(cause, fallback) }
    finally {
      if (refreshAfter) {
        if (currentRead) await currentRead
        await refresh()
      }
      pending.value = false
    }
  }
  const submit = (request: CreativeRequest) => run(() => invoke<string[]>('studio_submit', { request }), '無法加入創作佇列。')
  const importImage = () => run(() => invoke<string | null>('studio_import'), '無法匯入圖片。')
  const cancel = (id: string) => run(() => invoke<void>('studio_cancel', { id }), '無法取消工作。')
  const remove = (id: string) => run(() => invoke<void>('studio_delete', { id, confirmed: true }), '無法刪除作品。')
  const exportMedia = (id: string) => run(() => invoke<boolean>('studio_export', { id }), '無法匯出作品。', false)
  const setup = (action: 'install' | 'remove' | 'cancel') => run(() => invoke<void>('studio_setup', { action, confirmed: true }), '無法處理創作環境。')
  const rewrite = (model: string, prompt: string) => invoke<string>('studio_rewrite', { model, prompt })
  const media = (id: string) => invoke<ArrayBuffer>('studio_media', { id })
  return { status, statusError, error, pending, queue, refresh, monitor, dispose, submit, importImage, cancel, remove, exportMedia, setup, rewrite, media }
})

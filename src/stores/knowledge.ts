import { ref, shallowRef } from 'vue'
import { defineStore } from 'pinia'
import { invoke, isTauri } from '@tauri-apps/api/core'

export type KnowledgeBase = { id: number; name: string; files: number }
export type KnowledgeReport = { added: number; changed: number; unchanged: number; removed: number; warnings: string[] }

function errorText(error: unknown, fallback: string) {
  const message = error instanceof Error ? error.message : error
  return typeof message === 'string' && message.trim() ? message : fallback
}

export const useKnowledge = defineStore('knowledge', () => {
  const bases = shallowRef<KnowledgeBase[]>()
  const reports = ref(new Map<number, KnowledgeReport>())
  const loading = ref(false)
  const pending = ref(false)
  const listError = ref('')
  const error = ref('')
  let request: Promise<void> | undefined

  async function readBases() {
    loading.value = true
    try {
      if (!isTauri()) throw new Error('請在桌面應用程式中使用私人知識庫。')
      bases.value = await invoke<KnowledgeBase[]>('kb_list')
      listError.value = ''
    } catch (cause) {
      listError.value = errorText(cause, '無法取得知識庫。')
    } finally {
      loading.value = false
    }
  }

  function load() {
    request ??= readBases().finally(() => { request = undefined })
    return request
  }

  async function mutate<T>(work: () => Promise<T>, fallback: string) {
    if (pending.value) return
    pending.value = true
    error.value = ''
    try {
      if (!isTauri()) throw new Error('請在桌面應用程式中使用私人知識庫。')
      const result = await work()
      if (result !== null) {
        if (request) await request
        await load()
      }
      return result
    } catch (cause) {
      error.value = errorText(cause, fallback)
    } finally {
      pending.value = false
    }
  }

  function create(name: string) {
    const text = name.trim()
    if (!text) return
    return mutate(async () => {
      const base = await invoke<KnowledgeBase>('kb_create', { name: text })
      bases.value = [...(bases.value ?? []), base]
      return base
    }, '無法建立知識庫。')
  }

  function importFiles(id: number, folder: boolean) {
    return mutate(async () => {
      const report = await invoke<KnowledgeReport | null>('kb_import', { id, folder })
      if (report) reports.value.set(id, report)
      return report
    }, '無法匯入資料。')
  }

  function refresh(id: number) {
    return mutate(async () => {
      const report = await invoke<KnowledgeReport>('kb_refresh', { id })
      reports.value.set(id, report)
      return report
    }, '無法更新知識庫。')
  }

  return { bases, reports, loading, pending, listError, error, load, create, importFiles, refresh }
})

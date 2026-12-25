import { computed, ref, shallowRef } from 'vue'
import { defineStore } from 'pinia'
import { invoke, isTauri } from '@tauri-apps/api/core'
import type { Results, Task, TaskAction } from '../api/store'
import { useInference } from './inference'

type Connection = 'checking' | 'online' | 'offline'

export function storeErrorText(error: unknown, fallback: string): string {
  const message = error instanceof Error ? error.message : error
  return typeof message === 'string' && message.trim() ? message : fallback
}

export function canCancelDownload(task: Task) {
  return !task.installed && !task.cleaning && ['queued', 'downloading', 'paused', 'error'].includes(task.state)
}

export function canClearDownload(task: Task) {
  return task.state === 'canceled' && !task.installed && !task.cleaning && !task.cleanupError
    && Number.isFinite(task.retainedBytes) && task.retainedBytes > 0
}

export function canRetryCleanup(task: Task) {
  return task.state === 'canceled' && !!task.cleanupError && !task.cleaning && !task.installed
}

export const useModelStore = defineStore('model-store', () => {
  const ai = useInference()
  const home = shallowRef<Results>()
  const homeLoading = ref(false)
  const homeError = ref('')
  const connection = ref<Connection>('checking')
  const connectionError = ref('')
  const results = shallowRef<Results>()
  const searching = ref(false)
  const searchError = ref('')
  const submittedQuery = ref('')
  const tasks = shallowRef<Task[]>()
  const statusError = ref('')
  const scanError = ref('')
  const pending = ref(new Set<string>())
  let connectionRequest = 0
  let searchRequest = 0
  let poll: ReturnType<typeof setInterval> | undefined
  let statusRequest: Promise<void> | undefined

  const taskFor = computed(() => new Map(tasks.value?.map(task => [task.key, task])))
  const downloadLabel = computed(() => {
    if (statusError.value) return '下載狀態無法取得'
    if (!tasks.value) return '讀取下載狀態…'
    const counts = new Map<string, number>()
    for (const task of tasks.value) counts.set(task.state, (counts.get(task.state) ?? 0) + 1)
    const activity = [
      ['downloading', '下載中'], ['verifying', '驗證中'], ['queued', '排隊中'],
      ['paused', '已暫停'], ['error', '下載異常'],
    ]
    const labels = activity.flatMap(([state, label]) => {
      const count = counts.get(state)
      return count ? [`${label} ${count}`] : []
    })
    const cleaning = tasks.value.filter(task => task.cleaning).length
    if (cleaning) labels.push(`清理中 ${cleaning}`)
    return labels.join(' · ') || '無下載'
  })

  async function loadHome() {
    if (homeLoading.value) return
    homeLoading.value = true
    homeError.value = ''
    try {
      if (!isTauri()) throw new Error('請在桌面應用程式中查看模型推薦。')
      home.value = await invoke<Results>('store_home')
    } catch (error) {
      homeError.value = storeErrorText(error, '無法取得內建推薦。')
    } finally {
      homeLoading.value = false
    }
  }

  async function open() {
    clearSearch()
    void loadHome()
    const request = ++connectionRequest
    connection.value = 'checking'
    connectionError.value = ''
    try {
      if (!isTauri()) throw new Error('請在桌面應用程式中連線。')
      await invoke<void>('store_online')
      if (request === connectionRequest) connection.value = 'online'
    } catch (error) {
      if (request !== connectionRequest) return
      connection.value = 'offline'
      connectionError.value = storeErrorText(error, '無法連線到 Hugging Face。')
    }
  }

  function clearSearch() {
    searchRequest++
    submittedQuery.value = ''
    results.value = undefined
    searching.value = false
    searchError.value = ''
  }

  async function search(query: string) {
    const text = query.trim()
    if (!text) return
    const request = ++searchRequest
    submittedQuery.value = text
    results.value = undefined
    searchError.value = ''
    searching.value = true
    try {
      if (!isTauri()) throw new Error('請在桌面應用程式中搜尋。')
      const reply = await invoke<Results>('store_search', { query: text })
      if (request !== searchRequest) return
      results.value = reply
      connectionRequest++
      connection.value = 'online'
      connectionError.value = ''
    } catch (error) {
      if (request === searchRequest) searchError.value = storeErrorText(error, '無法搜尋 Hugging Face。')
    } finally {
      if (request === searchRequest) searching.value = false
    }
  }

  async function scanLibrary() {
    try {
      await ai.scan()
      scanError.value = ''
    } catch (error) {
      scanError.value = storeErrorText(error, '無法重新掃描模型庫。')
    }
  }

  async function readStatus() {
    try {
      const current = await invoke<Task[]>('store_status')
      // A newer transfer sample supersedes the connectivity probe taken on entry.
      // An unchanged offset can be a local partial file, so wait for fresh bytes.
      const advanced = current.some(task => {
        const last = taskFor.value.get(task.key)
        if (task.state === 'downloading' && task.speed > 0) return true
        return !!last && ['downloading','queued','paused','error'].includes(last.state)
          && ['downloading','verifying','completed'].includes(task.state)
          && task.received > last.received && (last.state === 'downloading' || task.state !== 'downloading')
      })
      if (advanced && connection.value !== 'online') {
        connectionRequest++
        connection.value = 'online'
        connectionError.value = ''
      }
      const completed = new Set(tasks.value?.filter(task => task.state === 'completed' && task.installed).map(task => task.installed))
      tasks.value = current
      statusError.value = ''
      if (current.some(task => task.state === 'completed' && task.installed && !completed.has(task.installed))) {
        void scanLibrary()
      }
    } catch (error) {
      statusError.value = storeErrorText(error, '無法取得下載狀態。')
    }
  }

  function refreshStatus() {
    if (!statusRequest) {
      statusRequest = readStatus().finally(() => { statusRequest = undefined })
    }
    return statusRequest
  }

  function monitor() {
    if (poll !== undefined) return
    if (!isTauri()) {
      statusError.value = '請在桌面應用程式中查看下載狀態。'
      return
    }
    void refreshStatus()
    poll = setInterval(() => { void refreshStatus() }, 500)
  }

  function dispose() {
    clearInterval(poll)
    poll = undefined
  }

  async function changeTask(key: string, action?: TaskAction) {
    if (pending.value.has(key)) return
    if (action === 'cancel' || action === 'discard' || action === 'clear' || action === 'retry') {
      const task = taskFor.value.get(key)
      if (statusError.value) throw new Error('無法確認目前的下載狀態。')
      const allowed = action === 'retry' ? canRetryCleanup : action === 'clear' ? canClearDownload : canCancelDownload
      if (!task || !allowed(task)) {
        throw new Error(task?.cleanupError || '下載狀態已變更，請再確認。')
      }
    }
    pending.value.add(key)
    try {
      if (action) await invoke<void>('store_action', { key, action })
      else await invoke<void>('store_download', { key })
      // Wait out an older poll before reading the result of the change.
      if (statusRequest) await statusRequest
      await refreshStatus()
    } finally {
      pending.value.delete(key)
    }
  }

  return {
    home, homeLoading, homeError, connection, connectionError, results, searching, searchError, submittedQuery,
    tasks, taskFor, statusError, scanError, pending, downloadLabel,
    loadHome, open, clearSearch, search, changeTask, monitor, dispose,
  }
})

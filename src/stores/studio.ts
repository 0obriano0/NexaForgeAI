import { defineStore } from 'pinia'
import { ref, shallowRef, watch } from 'vue'
import { hardwareSnapshot, loadSettings, saveSettings } from '../api'
import type { Settings, Snapshot } from '../api'

const HISTORY_DURATION_MS = 5 * 60 * 1000
const DEFAULT_INTERVAL_SECONDS = 2

function errorMessage(error: unknown, fallback: string): string {
  const message = error instanceof Error ? error.message : error
  return typeof message === 'string' && message.trim() ? message : fallback
}

export const useStudioStore = defineStore('studio', () => {
  const snapshot = shallowRef<Snapshot | null>(null)
  const settings = ref<Settings | null>(null)
  const history = shallowRef<{ time: number; data: Snapshot }[]>([])
  const hardwareError = ref('')
  const settingsError = ref('')
  const saving = ref(false)
  const refreshing = ref(false)

  let running = false
  let timer: ReturnType<typeof setTimeout> | undefined
  let pendingRefresh: Promise<void> | undefined
  let pendingLoad: Promise<boolean> | undefined
  let pendingSave: Promise<boolean> | undefined

  function clearTimer(): void {
    if (timer === undefined) return
    clearTimeout(timer)
    timer = undefined
  }

  function schedule(): void {
    clearTimer()
    if (!running) return

    const interval = settings.value?.interval ?? DEFAULT_INTERVAL_SECONDS
    timer = setTimeout(() => {
      timer = undefined
      void refresh()
    }, interval * 1000)
  }

  watch(() => settings.value?.interval, () => {
    if (timer !== undefined) schedule()
  }, { flush: 'sync' })

  async function takeSnapshot(): Promise<void> {
    try {
      const data = await hardwareSnapshot()
      const time = Date.now()
      history.value = [
        ...history.value.filter((entry) => entry.time >= time - HISTORY_DURATION_MS),
        { time, data },
      ]
      snapshot.value = data
      hardwareError.value = ''
    } catch (error) {
      const cutoff = Date.now() - HISTORY_DURATION_MS
      history.value = history.value.filter((entry) => entry.time >= cutoff)
      snapshot.value = null
      hardwareError.value = errorMessage(error, '無法取得硬體資料。')
    }
  }

  function refresh(): Promise<void> {
    if (pendingRefresh) return pendingRefresh

    clearTimer()
    refreshing.value = true
    pendingRefresh = takeSnapshot().finally(() => {
      pendingRefresh = undefined
      refreshing.value = false
      schedule()
    })
    return pendingRefresh
  }

  async function readSettings(): Promise<boolean> {
    try {
      settings.value = await loadSettings()
      settingsError.value = ''
      return true
    } catch (error) {
      settings.value = null
      settingsError.value = errorMessage(error, '無法取得設定。')
      return false
    }
  }

  function reloadSettings(): Promise<boolean> {
    if (pendingLoad) return pendingLoad
    if (pendingSave) return pendingSave.then(() => reloadSettings())

    pendingLoad = readSettings().finally(() => {
      pendingLoad = undefined
    })
    return pendingLoad
  }

  async function writeSettings(nextSettings: Settings): Promise<boolean> {
    try {
      settings.value = await saveSettings(nextSettings)
      settingsError.value = ''
      return true
    } catch (error) {
      settingsError.value = errorMessage(error, '無法儲存設定。')
      return false
    }
  }

  function save(nextSettings: Settings): Promise<boolean> {
    if (pendingSave) return Promise.resolve(false)

    const submitted = { ...nextSettings }
    const existingLoad = pendingLoad
    saving.value = true
    pendingSave = Promise.resolve(existingLoad)
      .then(() => writeSettings(submitted))
      .finally(() => {
        pendingSave = undefined
        saving.value = false
      })
    return pendingSave
  }

  function start(): void {
    if (running) return

    running = true
    void reloadSettings()
    void refresh()
  }

  function stop(): void {
    running = false
    clearTimer()
  }

  return {
    snapshot, settings, history, hardwareError, settingsError, saving, refreshing,
    start, stop, refresh, save, reloadSettings,
  }
})

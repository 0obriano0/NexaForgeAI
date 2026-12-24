import { invoke, isTauri } from '@tauri-apps/api/core'
import { createPinia, setActivePinia } from 'pinia'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { Settings, Snapshot } from '../src/api'
import { useStudioStore } from '../src/stores/studio'

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(), isTauri: vi.fn() }))

const settings: Settings = { interval: 2, modelDir: '', cacheDir: '', collapsed: false }
const snapshot: Snapshot = {
  cpuName: null, cores: null, threads: null, cpuUsage: 0,
  gpuName: null, gpuUsage: null, gpuTemp: null,
  vramTotal: null, vramFree: null, ramTotal: null, ramFree: null,
  os: null, cuda: null, vulkan: false, disks: [],
}

function deferred<T>() {
  let resolve!: (value: T) => void
  const promise = new Promise<T>((done) => { resolve = done })
  return { promise, resolve }
}

describe('useStudioStore', () => {
  const invokeMock = vi.mocked(invoke)
  const isTauriMock = vi.mocked(isTauri)
  let store: ReturnType<typeof useStudioStore>

  beforeEach(() => {
    vi.useFakeTimers()
    vi.setSystemTime(10_000)
    invokeMock.mockReset()
    isTauriMock.mockReturnValue(true)
    setActivePinia(createPinia())
    store = useStudioStore()
  })

  afterEach(() => {
    store.stop()
    vi.useRealTimers()
  })

  it('在瀏覽器預覽回報無法取得，儲存回傳失敗', async () => {
    isTauriMock.mockReturnValue(false)

    await store.refresh()
    expect(await store.reloadSettings()).toBe(false)
    expect(store.snapshot).toBeNull()
    expect(store.settings).toBeNull()
    expect(store.history).toEqual([])
    expect(store.hardwareError).toContain('無法取得')
    expect(store.settingsError).toContain('無法取得')

    expect(await store.save(settings)).toBe(false)
    expect(store.settings).toBeNull()
    expect(store.settingsError).toContain('無法儲存')
    expect(invokeMock).not.toHaveBeenCalled()
  })

  it('啟動立即取樣，依設定間隔輪詢並在停止後清除計時器', async () => {
    invokeMock.mockResolvedValueOnce({ ...settings, interval: 1 })
    invokeMock.mockResolvedValue(snapshot)

    store.start()
    store.start()
    await store.refresh()
    expect(invokeMock.mock.calls).toEqual([['load_settings'], ['hardware_snapshot']])
    expect(store.history).toEqual([{ time: 10_000, data: snapshot }])

    await vi.advanceTimersByTimeAsync(999)
    expect(invokeMock).toHaveBeenCalledTimes(2)
    await vi.advanceTimersByTimeAsync(1)
    expect(invokeMock).toHaveBeenCalledTimes(3)
    expect(store.snapshot).toEqual(snapshot)

    store.stop()
    await vi.advanceTimersByTimeAsync(10_000)
    expect(invokeMock).toHaveBeenCalledTimes(3)
  })

  it('合併進行中的取樣，以收到資料的時間記錄，停止後不排程', async () => {
    const request = deferred<Snapshot>()
    invokeMock.mockResolvedValueOnce(settings).mockReturnValueOnce(request.promise)
    store.start()
    const refresh = store.refresh()
    expect(store.refreshing).toBe(true)
    await vi.advanceTimersByTimeAsync(5_000)
    expect(invokeMock).toHaveBeenCalledTimes(2)

    store.stop()
    request.resolve(snapshot)
    await refresh
    expect(store.refreshing).toBe(false)
    expect(store.history).toEqual([{ time: 15_000, data: snapshot }])
    await vi.advanceTimersByTimeAsync(10_000)
    expect(invokeMock).toHaveBeenCalledTimes(2)
  })

  it('硬體失敗清除即時值、保留近五分鐘歷史，成功後清除錯誤', async () => {
    invokeMock.mockResolvedValueOnce(snapshot)
      .mockResolvedValueOnce(snapshot)
      .mockRejectedValueOnce('無法取得硬體取樣。')
      .mockResolvedValueOnce(snapshot)

    await store.refresh()
    vi.setSystemTime(20_000)
    await store.refresh()
    vi.setSystemTime(311_000)
    await store.refresh()
    expect(store.snapshot).toBeNull()
    expect(store.history).toEqual([{ time: 20_000, data: snapshot }])
    expect(store.hardwareError).toBe('無法取得硬體取樣。')
    expect(store.settingsError).toBe('')

    await store.refresh()
    expect(store.snapshot).toEqual(snapshot)
    expect(store.hardwareError).toBe('')
  })

  it('讀取設定失敗時可重試，並各自維護設定和硬體錯誤', async () => {
    invokeMock.mockRejectedValueOnce('無法開啟設定資料庫。')
      .mockRejectedValueOnce(new Error('無法取得硬體資料。'))
      .mockResolvedValueOnce(settings)

    expect(await store.reloadSettings()).toBe(false)
    expect(store.settings).toBeNull()
    expect(store.settingsError).toBe('無法開啟設定資料庫。')
    await store.refresh()
    expect(await store.reloadSettings()).toBe(true)
    expect(store.settings).toEqual(settings)
    expect(store.settingsError).toBe('')
    expect(store.hardwareError).toBe('無法取得硬體資料。')
  })

  it('儲存失敗保留原設定，成功採用桌面回傳值並更新輪詢間隔', async () => {
    const submitted: Settings = { ...settings, interval: 5 }
    const saved = { ...submitted, modelDir: 'E:\\NexaForgeData\\models' }
    invokeMock.mockResolvedValueOnce(settings)
      .mockResolvedValueOnce(snapshot)
      .mockRejectedValueOnce('無法寫入設定。')
      .mockResolvedValueOnce(saved)
      .mockResolvedValue(snapshot)

    store.start()
    await store.refresh()
    expect(await store.save(submitted)).toBe(false)
    expect(store.settings).toEqual(settings)
    expect(store.settingsError).toBe('無法寫入設定。')

    const saving = store.save(submitted)
    expect(store.saving).toBe(true)
    expect(await saving).toBe(true)
    expect(invokeMock).toHaveBeenLastCalledWith('save_settings', { settings: submitted })
    expect(store.settings).toEqual(saved)
    expect(store.settingsError).toBe('')
    expect(store.saving).toBe(false)

    await vi.advanceTimersByTimeAsync(4_999)
    expect(invokeMock).toHaveBeenCalledTimes(4)
    await vi.advanceTimersByTimeAsync(1)
    expect(invokeMock).toHaveBeenLastCalledWith('hardware_snapshot')
    expect(invokeMock).toHaveBeenCalledTimes(5)
  })

  it('先完成進行中的設定讀取，再寫入並處理寫入期間的重新讀取', async () => {
    const initial = deferred<Settings>()
    const submitted: Settings = { ...settings, collapsed: true }
    invokeMock.mockReturnValueOnce(initial.promise)
      .mockResolvedValueOnce(submitted)
      .mockResolvedValueOnce(submitted)

    const loading = store.reloadSettings()
    const saving = store.save(submitted)
    expect(invokeMock.mock.calls).toEqual([['load_settings']])
    initial.resolve(settings)
    await loading
    const reloading = store.reloadSettings()

    expect(await saving).toBe(true)
    expect(await reloading).toBe(true)
    expect(store.settings).toEqual(submitted)
    expect(invokeMock.mock.calls).toEqual([
      ['load_settings'], ['save_settings', { settings: submitted }], ['load_settings'],
    ])
  })
})

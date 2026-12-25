import { expect, it, vi } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import { invoke } from '@tauri-apps/api/core'
import type { Task } from '../src/api/store'
import { canClearDownload, canRetryCleanup, useModelStore } from '../src/stores/store'

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(), isTauri: () => true }))
vi.mock('../src/stores/inference', () => ({ useInference: () => ({ scan: vi.fn() }) }))

it('續傳只在收到新資料後清除離線警告，不因歷史進度誤判', async () => {
  setActivePinia(createPinia())
  const shop = useModelStore()
  const task = { key: 'test', state: 'paused', received: 11192850, speed: 0 }
  vi.mocked(invoke).mockImplementation(async cmd => {
    if (cmd === 'store_online') throw Error('離線')
    if (cmd === 'store_status') return [{ ...task }]
    if (cmd === 'store_home') return { offers: [] }
  })
  vi.useFakeTimers()
  await shop.open()
  shop.monitor()
  await vi.advanceTimersByTimeAsync(500)
  expect(shop.connection).toBe('offline')
  task.state = 'downloading'
  await vi.advanceTimersByTimeAsync(500)
  expect(shop.connection).toBe('offline')
  task.received += 4096
  await vi.advanceTimersByTimeAsync(500)
  shop.dispose()
  vi.useRealTimers()
  expect(shop.connection).toBe('online')
  expect(shop.connectionError).toBe('')
  expect(vi.mocked(invoke).mock.calls.filter(([cmd]) => cmd === 'store_online')).toHaveLength(1)
})

it('取消保留進度後須另行清除，已安裝或無所有權的檔案不能清除', async () => {
  setActivePinia(createPinia())
  const shop = useModelStore()
  const task = { key: 'partial', state: 'downloading', cleaning: false, installed: '', retainedBytes: 0, cleanupError: '' }
  const actions: string[] = []
  vi.mocked(invoke).mockImplementation(async (cmd, args) => {
    if (cmd === 'store_status') return [{...task}]
    if (cmd === 'store_action') {
      const {action} = args as {action: string}
      actions.push(action)
      task.state = 'canceled'
      task.retainedBytes = action === 'cancel' ? 12345678 : 0
    }
  })
  vi.useFakeTimers()
  try {
    shop.monitor()
    await vi.advanceTimersByTimeAsync(500)
    await expect(shop.changeTask(task.key,'clear')).rejects.toThrow()
    await shop.changeTask(task.key,'cancel')
    expect(shop.tasks?.[0].retainedBytes).toBe(12345678)
    for (const change of [{installed:'installed.gguf'}, {cleaning:true}, {cleanupError:'無法確認所有權'}]) {
      Object.assign(task,{installed:'',cleaning:false,cleanupError:''},change)
      await vi.advanceTimersByTimeAsync(500)
      await expect(shop.changeTask(task.key,'clear')).rejects.toThrow()
    }
    task.cleanupError = ''
    await vi.advanceTimersByTimeAsync(500)
    await shop.changeTask(task.key,'clear')
    expect(shop.tasks?.[0].retainedBytes).toBe(0)
    await expect(shop.changeTask(task.key,'clear')).rejects.toThrow()
    task.state='paused'
    await vi.advanceTimersByTimeAsync(500)
    await shop.changeTask(task.key,'discard')
    expect(actions).toEqual(['cancel','clear','discard'])
  } finally {
    shop.dispose()
    vi.useRealTimers()
  }
})

it('重試只檢查片段，失敗可再試，確認所有權後才恢復清除入口', async () => {
  setActivePinia(createPinia())
  const shop = useModelStore()
  const task: Task = {
    key: 'retry-partial', title: '測試模型', quant: 'Q4', state: 'canceled',
    received: 0, total: 9000, speed: 0, error: null, installed: null,
    retainedBytes: 0, cleanupError: '無法確認所有權', cleaning: false,
  }
  const actions: unknown[] = []
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === 'store_status') return [{ ...task }]
    if (command === 'store_action') {
      actions.push(args)
      if (actions.length === 1) throw Error('檔案暫時無法存取')
      if (actions.length === 3) {
        task.cleanupError = null
        task.retainedBytes = 4096
      }
    }
  })
  vi.useFakeTimers()
  try {
    shop.monitor()
    for (const change of [{ installed: 'installed.gguf' }, { cleaning: true }, { state: 'paused' }, { cleanupError: null }]) {
      Object.assign(task, { installed: null, cleaning: false, state: 'canceled', cleanupError: '無法確認所有權' }, change)
      await vi.advanceTimersByTimeAsync(500)
      await expect(shop.changeTask(task.key, 'retry')).rejects.toThrow()
    }
    task.cleanupError = '無法確認所有權'
    await vi.advanceTimersByTimeAsync(500)
    const current = () => shop.taskFor.get(task.key)!
    await expect(shop.changeTask(task.key, 'clear')).rejects.toThrow('無法確認所有權')
    await expect(shop.changeTask(task.key, 'retry')).rejects.toThrow('檔案暫時無法存取')
    expect(shop.pending.has(task.key)).toBe(false)
    expect(canRetryCleanup(current())).toBe(true)
    await shop.changeTask(task.key, 'retry')
    expect(canRetryCleanup(current())).toBe(true)
    expect(canClearDownload(current())).toBe(false)
    await shop.changeTask(task.key, 'retry')
    expect(current()).toMatchObject({ state: 'canceled', retainedBytes: 4096, cleanupError: null })
    expect(canRetryCleanup(current())).toBe(false)
    expect(canClearDownload(current())).toBe(true)
    expect(actions).toEqual(Array.from({ length: 3 }, () => ({ key: task.key, action: 'retry' })))
  } finally {
    shop.dispose()
    vi.useRealTimers()
  }
})

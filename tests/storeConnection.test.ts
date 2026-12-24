import { expect, it, vi } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import { invoke } from '@tauri-apps/api/core'
import { useModelStore } from '../src/stores/store'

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

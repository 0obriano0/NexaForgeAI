import { createPinia, setActivePinia } from 'pinia'
import { invoke } from '@tauri-apps/api/core'
import { expect, it, vi } from 'vitest'
import { type KnowledgeBase, useKnowledge } from '../src/stores/knowledge'

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(), isTauri: () => true }))

it('多庫各自接收匯入與增量結果，取消原生挑選時保留先前結果', async () => {
  setActivePinia(createPinia())
  const kb = useKnowledge()
  const backend = vi.mocked(invoke)
  const bases: KnowledgeBase[] = []
  backend.mockReset()
  backend.mockImplementation(async (command, args) => {
    if (command === 'kb_list') return structuredClone(bases)
    if (command === 'kb_create') {
      const base = { id: bases.length + 1, name: (args as { name: string }).name, files: 0 }
      bases.push(base)
      return { ...base }
    }
    if (command === 'kb_import') {
      const { id, folder } = args as { id: number; folder: boolean }
      if (!folder) return null
      bases[id - 1].files = 2
      return { added: 2, changed: 0, unchanged: 0, removed: 0, warnings: ['測試警告'] }
    }
    if (command === 'kb_refresh') return { added: 0, changed: 1, unchanged: 1, removed: 0, warnings: [] }
  })
  await kb.load()
  await kb.create(' 甲庫 ')
  await kb.create('乙庫')
  await kb.importFiles(2, true)
  expect(await kb.importFiles(2, false)).toBeNull()
  expect(kb.reports.get(2)).toMatchObject({ added: 2, warnings: ['測試警告'] })
  await kb.refresh(1)
  expect(kb.reports.get(1)).toMatchObject({ changed: 1, unchanged: 1 })
  expect(kb.bases).toEqual([{ id: 1, name: '甲庫', files: 0 }, { id: 2, name: '乙庫', files: 2 }])
  expect(backend).toHaveBeenCalledWith('kb_import', { id: 2, folder: true })
  expect(backend).toHaveBeenCalledWith('kb_import', { id: 2, folder: false })
  expect(backend).toHaveBeenCalledWith('kb_refresh', { id: 1 })
})

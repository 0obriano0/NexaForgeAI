import { createPinia, setActivePinia } from 'pinia'
import { invoke } from '@tauri-apps/api/core'
import { expect, it, vi } from 'vitest'
import { agentLineDiff, type AgentTask, useAgent } from '../src/stores/agent'

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(), isTauri: () => true }))

it('長檔保留實際原文及新行號，只帶出附近上下文，也能辨識換行差異', () => {
  const original = Array.from({ length: 2_400 }, (_, index) => `設定 ${index + 1} = 原本的文字`)
  const proposed = [...original]
  proposed[1_175] = '設定 1176 = 新文字'
  proposed.splice(1_580, 0, '額外設定')
  const { entries, coarse } = agentLineDiff(original.join('\r\n'), proposed.join('\r\n'))
  expect(coarse).toBe(false)
  expect(entries.filter(row => row.kind === 'removed' || row.kind === 'added')).toEqual([
    { before: 1176, kind: 'removed', text: '設定 1176 = 原本的文字\r\n' },
    { after: 1176, kind: 'added', text: '設定 1176 = 新文字\r\n' },
    { after: 1581, kind: 'added', text: '額外設定\r\n' },
  ])
  expect(entries).toContainEqual({ before: 1581, after: 1582, kind: 'same', text: '設定 1581 = 原本的文字\r\n' })
  expect(entries.length).toBeLessThan(20)
  expect(agentLineDiff('原文\r\n', '原文\n').entries).toEqual([
    { before: 1, kind: 'removed', text: '原文\r\n' },
    { after: 1, kind: 'added', text: '原文\n' },
  ])
  expect(agentLineDiff('原文', '原文\r').entries).toHaveLength(2)
})

it('部分完成可還原，還原失敗立即重新讀取已還原與尚未還原的檔案，並允許重試', async () => {
  setActivePinia(createPinia())
  const agent = useAgent()
  const backend = vi.mocked(invoke)
  const task: AgentTask = {
    id: 'partial', root: 'E:\\fixture', prompt: '修改合成樣本', model: 'fixture.gguf',
    state: 'partial', steps: [], answer: '未完整處理。', error: '', sources: [], changes: 2,
    created: ['created.txt'], restoredFiles: [], restorePending: [],
  }
  backend.mockReset()
  backend.mockImplementation(async command => {
    if (command === 'agent_status') return { root: task.root, tasks: [structuredClone(task)] }
    if (command !== 'agent_control') return
    if (!task.restoredFiles?.length) {
      task.restoredFiles = ['created.txt']
      task.restorePending = ['busy.txt：檔案使用中']
      throw Error('尚未完全還原。')
    }
    task.restoredFiles = ['created.txt', 'busy.txt']
    task.restorePending = []
    task.restored = true
  })
  vi.useFakeTimers()
  try {
    agent.monitor()
    await vi.advanceTimersByTimeAsync(500)
    const latest = () => agent.status!.tasks[0]
    expect(agent.active).toBeUndefined()
    expect(agent.canUndo(latest())).toBe(true)
    await agent.control(task.id, 'undo')
    expect(backend.mock.calls.some(([command]) => command === 'agent_control')).toBe(false)
    await agent.control(task.id, 'undo', { confirmCreated: task.created })
    expect(agent.error).toBe('尚未完全還原。')
    expect(latest()).toMatchObject({ restoredFiles: ['created.txt'], restorePending: ['busy.txt：檔案使用中'] })
    expect(agent.canUndo(latest())).toBe(true)
    await agent.control(task.id, 'undo', { confirmCreated: task.created })
    expect(latest()).toMatchObject({ restored: true, restoredFiles: ['created.txt', 'busy.txt'], restorePending: [] })
    expect(agent.canUndo(latest())).toBe(false)
  } finally {
    agent.dispose()
    vi.useRealTimers()
  }
})

it('使用原生授權、以模型路徑開始和控制單一任務，重新進入後讀回歷史', async () => {
  setActivePinia(createPinia())
  const agent = useAgent()
  const app = vi.mocked(invoke)
  const root = 'E:\\fixture'
  let selected: string | null = null
  const tasks: AgentTask[] = []
  app.mockReset()
  app.mockImplementation(async (command, args) => {
    if (command === 'agent_status') return { root: selected, tasks: structuredClone(tasks) }
    if (command === 'agent_pick') return (selected = root)
    if (command === 'agent_begin') {
      const { prompt, model } = args as { prompt: string; model: string }
      tasks.unshift({ id: '1', root, prompt, model, state: 'running', steps: [], answer: '', error: '', sources: [] })
      return '1'
    }
    if (command === 'agent_control') {
      const { action } = args as { action: 'pause' | 'resume' | 'cancel' }
      tasks[0].state = { pause: 'paused', resume: 'running', cancel: 'cancelled' }[action] as AgentTask['state']
    }
  })
  vi.useFakeTimers()
  try {
    agent.monitor()
    await vi.advanceTimersByTimeAsync(500)
    await agent.begin('查詢', 'fixture.gguf')
    await agent.pick()
    expect(app).toHaveBeenCalledWith('agent_pick')
    expect(agent.status?.root).toBe(root)
    expect(await agent.begin(' 查詢 ', 'fixture.gguf')).toBe('1')
    await agent.begin('第二件任務', 'fixture.gguf')
    await agent.control('other', 'cancel')
    await agent.control('1', 'resume')
    await agent.control('1', 'pause')
    await agent.control('1', 'resume')
    await agent.control('1', 'cancel')
    expect(app.mock.calls.filter(([command]) => command === 'agent_begin' || command === 'agent_control')).toEqual([
      ['agent_begin', { prompt: '查詢', model: 'fixture.gguf', mode: 'read' }],
      ['agent_control', { id: '1', action: 'pause' }],
      ['agent_control', { id: '1', action: 'resume' }],
      ['agent_control', { id: '1', action: 'cancel' }],
    ])
    agent.dispose()
    agent.monitor()
    await vi.advanceTimersByTimeAsync(500)
    expect(agent.status?.tasks).toEqual(tasks)
    expect(agent.active).toBeUndefined()
  } finally {
    agent.dispose()
    vi.useRealTimers()
  }
})

it('拒絕過期提案與刪除的批次授權，還原需核對根目錄及逐檔同意', async () => {
  setActivePinia(createPinia())
  const agent = useAgent()
  const app = vi.mocked(invoke)
  const root = 'E:\\fixture'
  let selectedRoot = root
  const task: AgentTask = {
    id: 'edit', root, prompt: '修改測試樣本', model: 'fixture.gguf', mode: 'edit',
    state: 'approval', steps: [], answer: '', error: '', sources: [], changes: 1,
    pending: { key: 'write-1', kind: 'write', path: 'nested/new.txt', before: null, after: '樣本' },
    created: ['nested/new.txt', 'extra.txt'],
  }
  app.mockReset()
  app.mockImplementation(async (command, args) => {
    if (command === 'agent_status') return { root: selectedRoot, tasks: [structuredClone(task)] }
    if (command === 'agent_control') {
      const { action } = args as { action: string }
      if (action === 'undo') throw Error('檔案已變更，無法還原。')
      if (action === 'allowWrites') task.pending = { key: 'delete-2', kind: 'delete', path: 'old.txt', before: '舊資料', after: null }
      if (action === 'reject') { task.state = 'cancelled'; task.pending = null }
    }
  })
  vi.useFakeTimers()
  try {
    agent.monitor()
    await vi.advanceTimersByTimeAsync(500)
    expect(agent.active?.id).toBe(task.id)
    await agent.begin('其他任務', 'fixture.gguf', 'edit')
    await agent.control(task.id, 'approve', { key: 'stale' })
    await agent.control(task.id, 'allowWrites', { key: 'write-1' })
    await agent.control(task.id, 'approve', { key: 'write-1' })
    await agent.control(task.id, 'allowWrites', { key: 'delete-2' })
    await agent.control(task.id, 'reject', { key: 'delete-2' })
    selectedRoot = 'E:\\different'
    await vi.advanceTimersByTimeAsync(500)
    await agent.control(task.id, 'undo', { confirmCreated: task.created })
    selectedRoot = root
    await vi.advanceTimersByTimeAsync(500)
    await agent.control(task.id, 'undo', { confirmCreated: ['nested/new.txt'] })
    await agent.control(task.id, 'undo', { confirmCreated: task.created })
    expect(agent.error).toBe('檔案已變更，無法還原。')
    expect(app.mock.calls.filter(([command]) => command === 'agent_begin' || command === 'agent_control')).toEqual([
      ['agent_control', { id: task.id, action: 'allowWrites', key: 'write-1' }],
      ['agent_control', { id: task.id, action: 'reject', key: 'delete-2' }],
      ['agent_control', { id: task.id, action: 'undo', confirmCreated: task.created }],
    ])
  } finally {
    agent.dispose()
    vi.useRealTimers()
  }
})

it('檢查逐次核對批准鍵、逾時與執行上限，拒絕不會執行', async () => {
  setActivePinia(createPinia())
  const agent = useAgent()
  const app = vi.mocked(invoke)
  const root = 'E:\\fixture'
  const task: AgentTask = {
    id: 'check', root, prompt: '檢查樣本', model: 'fixture.gguf', mode: 'check', state: 'approval',
    steps: [], answer: '', error: '', sources: [], attempts: 0, timeoutSeconds: 30,
    execution: { key: 'run-1', command: 'npm test', cwd: root },
  }
  let started = false
  app.mockReset()
  app.mockImplementation(async (command, args) => {
    if (command === 'agent_status') return { root, tasks: started ? [structuredClone(task)] : [] }
    if (command === 'agent_begin') { started = true; return task.id }
    if (command === 'agent_control') {
      const { action } = args as { action: string }
      if (action === 'execute') {
        task.attempts = 1
        task.execution = null
        task.state = 'running'
      }
      if (action === 'reject') {
        task.execution = null
        task.state = 'cancelled'
      }
    }
  })
  vi.useFakeTimers()
  try {
    agent.monitor()
    await vi.advanceTimersByTimeAsync(500)
    for (const timeout of [2, 121, 3.5, NaN]) await agent.begin('檢查', 'fixture.gguf', 'check', 'npm test', timeout)
    await agent.begin('檢查', 'fixture.gguf', 'check', ' npm test ')
    await agent.control(task.id, 'execute', { key: 'stale' })
    await agent.control(task.id, 'approve', { key: 'run-1' })
    await agent.control(task.id, 'execute', { key: 'run-1' })
    await agent.control(task.id, 'pause')
    await agent.control(task.id, 'execute', { key: 'run-1' })
    Object.assign(task, { state: 'approval', attempts: 3, execution: { key: 'run-4', command: 'npm test', cwd: root } })
    await vi.advanceTimersByTimeAsync(500)
    await agent.control(task.id, 'execute', { key: 'run-4' })
    Object.assign(task, { attempts: 1, execution: { key: 'run-2', command: 'npm test', cwd: root } })
    await vi.advanceTimersByTimeAsync(500)
    await agent.control(task.id, 'reject', { key: 'run-2' })
    expect(app.mock.calls.filter(([command]) => command === 'agent_begin' || command === 'agent_control')).toEqual([
      ['agent_begin', { prompt: '檢查', model: 'fixture.gguf', mode: 'check', command: 'npm test', timeoutSeconds: 30 }],
      ['agent_control', { id: task.id, action: 'execute', key: 'run-1' }],
      ['agent_control', { id: task.id, action: 'reject', key: 'run-2' }],
    ])
  } finally {
    agent.dispose()
    vi.useRealTimers()
  }
})

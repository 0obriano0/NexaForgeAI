import { computed, ref, shallowRef } from 'vue'
import { defineStore } from 'pinia'
import { invoke, isTauri } from '@tauri-apps/api/core'

export type AgentMode = 'read' | 'edit' | 'check'
export type AgentProposal = { key: string; kind: 'write' | 'delete'; path: string; before: string | null; after: string | null }
export type AgentExecution = { key: string; command: string; cwd: string }
export const maxAgentAttempts = 3

export function validAgentTimeout(value: unknown): value is number {
  return typeof value === 'number' && Number.isInteger(value) && value >= 3 && value <= 120
}

type DiffRow = { before?: number; after?: number; kind: 'same' | 'removed' | 'added'; text: string }
type DiffEntry = DiffRow | { kind: 'gap'; count: number }

export function agentLineDiff(original: string | null, proposed: string | null) {
  const lines = (value: string | null) => value?.match(/[^\r\n]*(?:\r\n|\n|\r)|[^\r\n]+$/g) ?? []
  const before = lines(original), after = lines(proposed)
  const rows: DiffRow[] = []
  let i = 0, j = 0
  let endBefore = before.length, endAfter = after.length
  function appendContext() {
    rows.push({ before: i + 1, after: j + 1, kind: 'same', text: before[i] })
    i++
    j++
  }
  while (i < endBefore && j < endAfter && before[i] === after[j]) appendContext()
  while (endBefore > i && endAfter > j && before[endBefore - 1] === after[endAfter - 1]) {
    endBefore--
    endAfter--
  }

  let coarse = false
  while (i < endBefore || j < endAfter) {
    if (i < endBefore && j < endAfter && before[i] === after[j]) {
      appendContext()
      continue
    }

    // Search a bounded window for the next equal line, then resume linear scanning.
    let cutBefore = endBefore, cutAfter = endAfter
    if (i < endBefore && j < endAfter) {
      let found = false
      for (let distance = 1; distance <= 32 && !found; distance++) {
        for (let skipBefore = Math.ceil(distance / 2); skipBefore <= distance; skipBefore++) {
          const skipAfter = distance - skipBefore
          const pairs = [[i + skipBefore, j + skipAfter], [i + skipAfter, j + skipBefore]]
          const match = pairs.find(([a, b]) => a < endBefore && b < endAfter && before[a] === after[b])
          if (match) { [cutBefore, cutAfter] = match; found = true; break }
        }
      }
      if (!found && (endBefore - i > 1 || endAfter - j > 1)) coarse = true
    }
    while (i < cutBefore) rows.push({ before: i + 1, kind: 'removed', text: before[i++] })
    while (j < cutAfter) rows.push({ after: j + 1, kind: 'added', text: after[j++] })
  }
  while (i < before.length) appendContext()

  const entries: DiffEntry[] = []
  for (let start = 0; start < rows.length;) {
    if (rows[start].kind !== 'same') { entries.push(rows[start++]); continue }
    let end = start + 1
    while (end < rows.length && rows[end].kind === 'same') end++
    const left = start > 0 ? Math.min(3, end - start) : 0
    const right = end < rows.length ? Math.min(3, end - start - left) : 0
    entries.push(...rows.slice(start, start + left))
    if (end - start > left + right) entries.push({ kind: 'gap', count: end - start - left - right })
    entries.push(...rows.slice(end - right, end))
    start = end
  }
  return { entries, coarse }
}

export type AgentTask = {
  id: string
  root: string
  prompt: string
  model: string
  state: 'running' | 'paused' | 'approval' | 'cancelled' | 'done' | 'partial' | 'error'
  steps: string[]
  answer: string
  error: string
  sources: string[]
  mode?: AgentMode
  pending?: AgentProposal | null
  allowWrites?: boolean
  changes?: number
  restored?: boolean
  restoredFiles?: string[]
  restorePending?: string[]
  created?: string[]
  command?: string
  timeoutSeconds?: number
  attempts?: number
  output?: string
  exitCode?: number | null
  execution?: AgentExecution | null
}

type AgentStatus = { root: string | null; tasks: AgentTask[] }
type AgentAction = 'pause' | 'resume' | 'cancel' | 'approve' | 'allowWrites' | 'reject' | 'undo' | 'execute'

function errorText(error: unknown, fallback: string) {
  const message = error instanceof Error ? error.message : error
  return typeof message === 'string' && message.trim() ? message : fallback
}

export const useAgent = defineStore('agent', () => {
  const status = shallowRef<AgentStatus>()
  const statusError = ref('')
  const error = ref('')
  const pending = ref(false)
  const active = computed(() => status.value?.tasks.find(task => ['running', 'paused', 'approval'].includes(task.state)))
  let poll: ReturnType<typeof setInterval> | undefined
  let reading: Promise<void> | undefined

  async function readStatus() {
    try {
      status.value = await invoke<AgentStatus>('agent_status')
      statusError.value = ''
    } catch (cause) {
      statusError.value = errorText(cause, '無法取得 Agent 任務狀態。')
    }
  }

  function refresh() {
    reading ??= readStatus().finally(() => { reading = undefined })
    return reading
  }

  function monitor() {
    if (poll !== undefined) return
    if (!isTauri()) {
      statusError.value = '請在桌面應用程式中使用 Agent。'
      return
    }
    void refresh()
    poll = setInterval(() => { void refresh() }, 500)
  }

  function dispose() {
    clearInterval(poll)
    poll = undefined
  }

  async function run<T>(work: () => Promise<T>, fallback: string): Promise<T | undefined> {
    if (pending.value || statusError.value || !status.value) return
    pending.value = true
    error.value = ''
    try {
      return await work()
    } catch (cause) {
      error.value = errorText(cause, fallback)
    } finally {
      if (reading) await reading
      await refresh()
      pending.value = false
    }
  }

  function pick() {
    if (active.value) return
    return run(() => invoke<string | null>('agent_pick'), '無法選擇工作資料夾。')
  }

  function begin(prompt: string, model: string, mode: AgentMode = 'read', command = '', timeoutSeconds = 30) {
    const text = prompt.trim()
    if (!status.value?.root || active.value || !text || !model) return
    const checkCommand = command.trim()
    if (mode === 'check' && (!checkCommand || !validAgentTimeout(timeoutSeconds))) {
      error.value = '請輸入檢查指令，並將逾時設定為 3 至 120 秒間的整數。'
      return
    }
    const args = { prompt: text, model, mode, ...(mode === 'check' ? { command: checkCommand, timeoutSeconds } : {}) }
    return run(() => invoke<string>('agent_begin', args), '無法開始任務。')
  }

  function canUndo(task: AgentTask) {
    return !active.value && !!status.value?.root && status.value.root === task.root && !task.restored
      && ((task.changes ?? 0) > 0 || !!task.restorePending?.length) && ['done', 'partial', 'cancelled', 'error'].includes(task.state)
  }

  function control(id: string, action: AgentAction, options: { key?: string; confirmCreated?: string[] } = {}) {
    if (action === 'undo') {
      const task = status.value?.tasks.find(task => task.id === id)
      if (!task || !canUndo(task)) return
      const created = task.created ?? []
      const confirmed = options.confirmCreated ?? []
      if (created.length !== confirmed.length || created.some((path, index) => path !== confirmed[index])) {
        error.value = '請逐檔確認還原時要移除的新增檔案。'
        return
      }
      return run(() => invoke<void>('agent_control', { id, action, confirmCreated: [...confirmed] }), '無法還原任務。')
    }
    const current = active.value
    if (!current || current.id !== id) return
    if (action === 'execute' || action === 'approve' || action === 'allowWrites' || action === 'reject') {
      const key = options.key
      const execution = current.mode === 'check' ? current.execution : undefined
      const validKey = action === 'execute' ? current.pending ? undefined : execution?.key
        : action === 'reject' ? execution?.key ?? current.pending?.key
          : execution ? undefined : current.pending?.key
      if (current.state !== 'approval' || !key || validKey !== key) {
        error.value = '待批准的項目已變更，請重新核對內容。'
        return
      }
      if (action === 'execute' && (!validAgentTimeout(current.timeoutSeconds) || (current.attempts ?? 0) >= maxAgentAttempts)) {
        error.value = '無法確認逾時設定，或已達執行次數上限。'
        return
      }
      if (action === 'allowWrites' && (current.mode === 'check' || current.pending?.kind !== 'write')) return
      return run(() => invoke<void>('agent_control', { id, action, key }), '無法處理批准或拒絕。')
    }
    if (current.mode === 'check' && action !== 'cancel') return
    if ((action === 'pause' && current.state !== 'running') || (action === 'resume' && current.state !== 'paused')) return
    return run(() => invoke<void>('agent_control', { id, action }), '無法變更任務狀態。')
  }

  return { status, statusError, error, pending, active, monitor, dispose, pick, begin, control, canUndo }
})

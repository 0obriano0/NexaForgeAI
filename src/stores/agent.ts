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

export type AgentTask = {
  id: string
  root: string
  prompt: string
  model: string
  state: 'running' | 'paused' | 'approval' | 'cancelled' | 'done' | 'error'
  steps: string[]
  answer: string
  error: string
  sources: string[]
  mode?: AgentMode
  pending?: AgentProposal | null
  allowWrites?: boolean
  changes?: number
  restored?: boolean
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
      const result = await work()
      if (reading) await reading
      await refresh()
      return result
    } catch (cause) {
      error.value = errorText(cause, fallback)
    } finally {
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
      && (task.changes ?? 0) > 0 && ['done', 'cancelled', 'error'].includes(task.state)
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

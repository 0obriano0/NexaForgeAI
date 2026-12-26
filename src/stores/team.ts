import { computed, ref, shallowRef } from 'vue'
import { defineStore } from 'pinia'
import { invoke, isTauri } from '@tauri-apps/api/core'
import { useChats } from './chats'

export type TeamPlot = { items: { event: string; shots: number[]; status: 'covered' | 'missing' | 'crowded' | 'conflict' | 'uncertain'; note: string }[]; error: string; board: string }
export const teamBoardFields = ['分鏡', '圖片提示詞', '影片提示詞'] as const

export function teamBoardFingerprint(value: string) {
  try {
    const rows: unknown = JSON.parse(value.trim().replace(/^\x60\x60\x60(?:json)?\s*([\s\S]*?)\s*\x60\x60\x60$/i, '$1'))
    if (!Array.isArray(rows) || rows.length !== 4) return
    if (!rows.every(row => row && typeof row === 'object' && !Array.isArray(row)
      && teamBoardFields.every(field => typeof row[field] === 'string'))) return
    return JSON.stringify(rows.map(row => teamBoardFields.map(field => row[field])))
  } catch { return undefined }
}

export type TeamStep = {
  id: number; title: string; kind: string; model: string; instruction: string; input: string; output: string
  status: 'waiting' | 'running' | 'review' | 'failed' | 'done' | 'question'; error: string
  attempts: number; assets: string[]; choice: string; history: string[]
  plot?: TeamPlot | null
}
export type Team = {
  id: number; title: string; goal: string; mode: 'story' | 'general'; model: string; reviewer: string
  status: 'plan' | 'running' | 'review' | 'paused' | 'stopped' | 'failed' | 'done' | 'question'
  message: string; steps: TeamStep[]; documents: string[]; inputs: string[]
}
export type TeamRequest = Pick<Team, 'title' | 'goal' | 'mode' | 'model' | 'reviewer' | 'documents' | 'inputs'> & { parent: number | null }
type TeamAction = { id: number; action: 'approve' | 'pause' | 'stop' | 'resume' | 'retry' | 'edit' | 'answer' | 'add' | 'check' | 'reselect'; step?: number; value?: string; model?: string; choice?: string }

export const teamStates: Record<Team['status'], string> = {
  plan: '等待確認計畫', running: '執行中', review: '等待審核', paused: '已暫停', stopped: '已停止', failed: '未完成', done: '已完成', question: '等待補充資料',
}
export const stepStates: Record<TeamStep['status'], string> = {
  waiting: '等待中', running: '進行中', review: '等待審核', failed: '失敗', done: '已完成', question: '需要補充',
}
export const teamKinds: Record<string, string> = {
  text: '文字', bible: '設定表', board: '分鏡', reference: '參考圖', shot: '鏡頭圖片', image: '圖片', video: '影片', mesh: '3D', turntable: '3D 旋轉展示', join: '接片',
}

export function teamError(cause: unknown) {
  const message = cause instanceof Error ? cause.message : cause
  return typeof message === 'string' && message.trim() ? message : '無法處理 AI 團隊工作。'
}

export const useTeam = defineStore('team', () => {
  const chats = useChats()
  const teams = shallowRef<Team[]>([])
  const statusError = ref('')
  const error = ref('')
  const pending = ref(false)
  const creatorOpen = ref(false)
  const creatorParent = ref<number | null>(null)
  const boardDrafts = new Map<number, string>()
  const byNode = computed(() => {
    const map = new Map<number, { team: Team; step?: TeamStep }>()
    for (const team of teams.value) {
      map.set(team.id, { team })
      for (const step of team.steps) map.set(step.id, { team, step })
    }
    return map
  })
  let poll: ReturnType<typeof setInterval> | undefined
  let reading: Promise<void> | undefined
  let treeSignature = ''

  async function syncTree() {
    const keys = [...byNode.value.keys()].sort((a, b) => a - b).join(',')
    if (keys === treeSignature) return
    await chats.reload()
    treeSignature = keys
  }

  async function read() {
    try {
      const latest = await invoke<Team[]>('team_list')
      teams.value = latest
      await syncTree()
      statusError.value = ''
    } catch (cause) { statusError.value = teamError(cause) }
  }

  function refresh() {
    reading ??= read().finally(() => { reading = undefined })
    return reading
  }

  function monitor() {
    if (poll !== undefined || !isTauri()) return
    void refresh()
    poll = setInterval(() => {
      const needsRefresh = teams.value.some(team => team.status === 'running' || team.steps.some(step =>
        step.status === 'running' || (step.kind === 'board' && step.status === 'review')))
      if (needsRefresh || pending.value || statusError.value) void refresh()
    }, 1000)
  }

  function dispose() { clearInterval(poll); poll = undefined }

  function showCreator(parent: number | null = null) {
    if (pending.value || chats.busy || chats.loading) return
    if (!isTauri()) { error.value = '請在桌面應用程式中建立 AI 團隊。'; return }
    creatorParent.value = parent
    error.value = ''
    creatorOpen.value = true
  }

  async function run(work: () => Promise<Team>, onSuccess?: () => void) {
    if (pending.value) return
    pending.value = true
    error.value = ''
    try {
      const team = await work()
      onSuccess?.()
      if (reading) await reading
      teams.value = [team, ...teams.value.filter(item => item.id !== team.id)]
      try { await syncTree() } catch (cause) { statusError.value = teamError(cause) }
      await refresh()
      return team
    } catch (cause) { error.value = teamError(cause) }
    finally { pending.value = false }
  }

  async function create(request: TeamRequest) {
    const team = await run(() => invoke<Team>('team_create', { request }))
    if (!team) return
    creatorOpen.value = false
    await chats.open(team.id)
    return team
  }
  function action(args: TeamAction) {
    return run(() => invoke<Team>('team_action', args), () => {
      if (args.step !== undefined && (args.action === 'retry' || args.action === 'approve')) boardDrafts.delete(args.step)
    })
  }
  return { teams, byNode, error, statusError, pending, creatorOpen, creatorParent, boardDrafts, monitor, dispose, showCreator, create, action }
})

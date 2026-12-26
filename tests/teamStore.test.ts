import { createPinia, setActivePinia } from 'pinia'
import { invoke } from '@tauri-apps/api/core'
import { expect, it, vi } from 'vitest'
import { teamBoardFingerprint, type Team, useTeam } from '../src/stores/team'

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(), isTauri: () => true }))
vi.mock('../src/stores/chats', () => ({ useChats: () => ({ reload: vi.fn(), open: vi.fn() }) }))

it('核對比對實際欄位與分鏡順序，忽略 JSON 排版與欄位順序', () => {
  const rows = Array.from({ length: 4 }, (_, index) => ({ 分鏡: `樣本 ${index}`, 圖片提示詞: '樣本欄位 A', 影片提示詞: '樣本欄位 B' }))
  const reordered = rows.map(row => ({ 影片提示詞: row.影片提示詞, 分鏡: row.分鏡, 圖片提示詞: row.圖片提示詞 }))
  const fingerprint = teamBoardFingerprint(JSON.stringify(rows))
  expect(fingerprint).toBeDefined()
  expect(teamBoardFingerprint(JSON.stringify(reordered, null, 2))).toBe(fingerprint)
  expect(teamBoardFingerprint(JSON.stringify([...rows].reverse()))).not.toBe(fingerprint)
  reordered[0].影片提示詞 += ' 更新'
  expect(teamBoardFingerprint(JSON.stringify(reordered))).not.toBe(fingerprint)
  expect(teamBoardFingerprint('無效 JSON')).toBeUndefined()
})

it('核對期間保留草稿，只有另行核准或重做才清除，換圖帶指定作品', async () => {
  setActivePinia(createPinia())
  const store = useTeam()
  const backend = vi.mocked(invoke)
  const team: Team = { id: 1, title: '樣本隊伍', mode: 'story', goal: '', model: '', reviewer: '', status: 'review', message: '', steps: [], documents: [], inputs: [] }
  let finishCheck: (value: Team) => void = () => {}
  backend.mockReset()
  backend.mockImplementation(async (command, args) => {
    if (command === 'team_list') return [team]
    if (command === 'team_action' && (args as { action: string }).action === 'check') {
      return new Promise<Team>(resolve => { finishCheck = resolve })
    }
    return team
  })
  store.boardDrafts.set(2, '保留的草稿')
  const checking = store.action({ id: 1, action: 'check', step: 2, value: '目前的分鏡' })
  expect(store.pending).toBe(true)
  expect(store.boardDrafts.get(2)).toBe('保留的草稿')
  finishCheck(team)
  await checking
  expect(store.boardDrafts.get(2)).toBe('保留的草稿')
  await store.action({ id: 1, action: 'retry', step: 2 })
  expect(store.boardDrafts.has(2)).toBe(false)
  await store.action({ id: 1, action: 'reselect', step: 3, choice: '00000000000000000003' })
  expect(backend.mock.calls.filter(([command]) => command === 'team_action')).toEqual([
    ['team_action', { id: 1, action: 'check', step: 2, value: '目前的分鏡' }],
    ['team_action', { id: 1, action: 'retry', step: 2 }],
    ['team_action', { id: 1, action: 'reselect', step: 3, choice: '00000000000000000003' }],
  ])
})

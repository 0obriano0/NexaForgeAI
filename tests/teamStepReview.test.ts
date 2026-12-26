import { createPinia } from 'pinia'
import { createSSRApp } from 'vue'
import { renderToString } from 'vue/server-renderer'
import { expect, it, vi } from 'vitest'
import TeamStepPanel from '../src/components/team/TeamStepPanel.vue'
import type { Team, TeamStep } from '../src/stores/team'

vi.mock('../src/stores/chats', () => ({ useChats: () => ({ models: [], modelName: (path: string) => path }) }))
vi.mock('../src/components/creative/MediaPreview.vue', () => ({ default: () => null }))

async function renderBoard(output: string) {
  const step: TeamStep = {
    id: 2, title: '測試分鏡', kind: 'board', model: 'fixture.gguf', instruction: '', input: '', output,
    status: 'review', error: '', attempts: 1, assets: [], choice: '', history: [],
  }
  const team: Team = {
    id: 1, title: '測試', goal: '', mode: 'story', model: '', reviewer: '', status: 'review', message: '', steps: [step], documents: [], inputs: [],
  }
  return renderToString(createSSRApp(TeamStepPanel, { team, step }).use(createPinia()))
}

function button(html: string, id: string) {
  const tag = html.match(new RegExp(`<button[^>]*data-testid="${id}"[^>]*>`))?.[0]
  expect(tag).toBeDefined()
  return tag!
}

it('四列分鏡有空白欄時可重新核對，核准仍需完整欄位', async () => {
  const rows = Array.from({ length: 4 }, () => ({ 分鏡: '測試欄位', 圖片提示詞: '樣本 A', 影片提示詞: '樣本 B' }))
  rows[3].分鏡 = ''
  const incomplete = await renderBoard(JSON.stringify(rows))
  expect(button(incomplete, 'team-plot-check')).not.toMatch(/\bdisabled\b/)
  expect(button(incomplete, 'team-step-approve')).toMatch(/\bdisabled\b/)
  const wrongLength = await renderBoard(JSON.stringify(rows.slice(0, 3)))
  expect(button(wrongLength, 'team-plot-check')).toMatch(/\bdisabled\b/)
  rows[3].分鏡 = '補齊測試欄位'
  const complete = await renderBoard(JSON.stringify(rows))
  expect(button(complete, 'team-plot-check')).not.toMatch(/\bdisabled\b/)
  expect(button(complete, 'team-step-approve')).not.toMatch(/\bdisabled\b/)
})

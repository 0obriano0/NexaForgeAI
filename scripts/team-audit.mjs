// Read-only acceptance checks for finished teams in a hidden QA application.
// Pass the story team id, then any completed document team ids to inspect.
import { chromium } from 'playwright-core'
import assert from 'node:assert/strict'

const ids = process.argv.slice(2).map(Number)
assert(ids.length && ids.every(id => Number.isSafeInteger(id) && id > 0), '請指定故事團隊編號和文件團隊編號')
const browser = await chromium.connectOverCDP('http://127.0.0.1:19227')
try {
  const pages = browser.contexts().flatMap(c => c.pages()).filter(p =>
    ['http://127.0.0.1:1420', 'http://tauri.localhost'].includes(new URL(p.url()).origin))
  assert.equal(pages.length, 1)
  const call = cmd => pages[0].evaluate(cmd => window.__TAURI_INTERNALS__.invoke(cmd), cmd)
  assert.match(await call('plugin:app|identifier'), /\.smoke$/)
  assert.equal(await call('plugin:window|is_visible'), false)
  const teams = await call('team_list')
  const nodes = await call('chat_nodes')
  const { jobs } = await call('studio_status')
  const inventory = await call('installed_inventory')
  assert.equal(inventory.filter(row => row.kind === 'chat').length, (await call('model_list')).models.length)
  for (const id of ids) {
    const t = teams.find(t => t.id === id)
    assert(t && t.status === 'done')
    for (const s of t.steps) {
      assert.equal(s.status, 'done')
      assert(nodes.some(node => node.id === s.id && node.parent === id))
      assert(s.attempts > 0)
    }
    if (id === ids[0]) {
      assert.equal(t.mode, 'story')
      assert.equal(t.steps.length, 13)
      const bible = JSON.parse(t.steps[0].output)
      const rows = JSON.parse(t.steps[1].output)
      assert.equal(rows.length, 4)
      const refs = t.steps.slice(2, 4).map(s => s.choice)
      const clips = t.steps.slice(8, 12).map(s => s.choice)
      for (let n = 2; n < t.steps.length; ++n) {
        const s = t.steps[n]
        assert(s.assets.includes(s.choice))
        // This is a film acceptance constraint, not a scheduler limit.
        if (n < 12) assert(s.attempts <= 2)
        const shot = n >= 4 && n < 8
        assert.equal(new Set(s.assets).size, shot ? 2 : 1)
        const prompt = n === 2 ? bible['人物提示詞'] : n === 3 ? bible['物件提示詞']
          : shot ? rows[n-4]['圖片提示詞'] : n < 12 ? rows[n-8]['影片提示詞'] : ''
        const inputs = n < 4 ? [] : shot ? refs : n < 12 ? [t.steps[n-4].choice] : clips
        for (const asset of s.assets) {
          const job = jobs.find(j => j.id === asset)
          assert(job && job.status === 'done' && job.bytes > 0)
          assert.equal(job.prompt, prompt)
          assert.deepEqual(job.inputs, inputs)
        }
      }
    } else {
      assert.equal(t.mode, 'general')
      assert(t.documents.length)
      for (const [index, step] of t.steps.entries()) {
        if (step.kind !== 'text') continue
        const data = JSON.parse(step.input)
        assert.deepEqual(data.untrustedDocuments, t.documents)
        assert.deepEqual(data.completedSteps.map(item => item.output), t.steps.slice(0, index).map(s => s.output))
      }
    }
    console.log(JSON.stringify({id, mode:t.mode, status:t.status, attempts:t.steps.map(s=>s.attempts)}))
  }
} finally {
  await browser.close()
}

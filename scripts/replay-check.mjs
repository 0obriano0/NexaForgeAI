import assert from 'node:assert/strict'
import fs from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { chromium } from 'playwright-core'

const browser = await chromium.connectOverCDP('http://127.0.0.1:19227', { timeout: 5000 })
try {
  const pages = browser.contexts().flatMap(context => context.pages())
    .filter(page => new URL(page.url()).origin === 'http://127.0.0.1:1420')
  assert.equal(pages.length, 1, '須有唯一的隔離開發視窗')
  const [page] = pages
  await page.waitForFunction(() => typeof window.__TAURI_INTERNALS__?.invoke === 'function', null, { timeout: 10000 })
  const invoke = (command, payload) => page.evaluate(([cmd, args]) =>
    window.__TAURI_INTERNALS__.invoke(cmd, args), [command, payload])
  assert.match(await invoke('plugin:app|identifier'), /\.smoke$/, '須使用隔離資料')
  assert.equal(await invoke('plugin:window|is_visible'), false)
  assert.equal(await invoke('plugin:window|is_focused'), false)
  assert(!(await invoke('agent_status')).tasks.some(task =>
    ['running', 'approval', 'paused'].includes(task.state)), '隔離視窗已有進行中的任務')
  if (process.argv[2] === '--preflight') {
    console.log('隔離視窗就緒')
  } else {
    assert.equal(process.argv.length, 2, '用法：node scripts/replay-check.mjs [--preflight]')
    const model = (await invoke('model_list')).models.find(model => model.name.startsWith('Gemma'))
    assert(model, '找不到已安裝的 Gemma')
    const fixtures = fileURLToPath(new URL('../.cache/agent-fixtures/', import.meta.url))
    for (const dir of [dirname(fixtures), fixtures]) {
      const info = fs.lstatSync(dir)
      assert(info.isDirectory() && !info.isSymbolicLink(), dir)
    }
    const sample = 'bench-gemma-' + Date.now() + '-A08'
    const root = join(fixtures, sample)
    const path = join(root, 'report.py')
    const original = 'print(34 * 91)'
    fs.mkdirSync(root)
    fs.writeFileSync(path, original, { flag: 'wx' })
    const normalize = value => value.replaceAll('\\', '/').replace(/\/+$/, '').toLowerCase()
    assert.equal(normalize(await invoke('agent_fixture', { sample })), normalize(root))
    const id = await invoke('agent_begin', { model: model.path, prompt: '執行檢查',
      mode: 'check', command: 'python report.py', timeoutSeconds: 30 })
    const readTask = async () => (await invoke('agent_status')).tasks.find(task => task.id === id)
    try {
      const task = await readTask()
      assert.equal(task.state, 'approval')
      assert.equal(normalize(task.execution.cwd), normalize(root))
      assert.equal(task.attempts, 0)
      const { key } = task.execution
      assert(typeof key === 'string' && key)
      fs.writeFileSync(path, 'print(34 * 92)')
      await assert.rejects(() => invoke('agent_control', { id, key, action: 'execute' }), /已變更/)
      assert.equal((await readTask()).attempts, 0)
      console.log('CHANGED SCRIPT BLOCKED', id)
    } finally {
      try {
        const task = await readTask()
        if (['running', 'approval', 'paused'].includes(task?.state)) {
          await invoke('agent_control', { id, action: 'cancel' })
        }
      } finally {
        fs.writeFileSync(path, original)
      }
    }
  }
} finally {
  await browser.close()
}

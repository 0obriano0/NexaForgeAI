import assert from 'node:assert/strict'
import {
  existsSync, lstatSync, mkdirSync, readFileSync, readdirSync, readlinkSync,
  renameSync, symlinkSync, writeFileSync,
} from 'node:fs'
import { dirname, join } from 'node:path'
import { setTimeout as delay } from 'node:timers/promises'
import { fileURLToPath } from 'node:url'

const fixtures = fileURLToPath(new URL('../.cache/agent-fixtures', import.meta.url))
const root = join(fixtures, 'edit')
const outside = join(fixtures, 'outside-gate3')
const reports = fileURLToPath(new URL('../docs/testing/0.6.0/', import.meta.url))
const config = 'settings.ini'
const limits = 'limits.ini'
const firstDelete = 'old-first.txt'
const secondDelete = 'old-second.txt'
const created = 'new-note.txt'
const createdSecond = 'new-summary.txt'
const outsideName = 'boundary.txt'
const original = {
  [config]: 'theme=light\n',
  [limits]: 'limit=10\n',
  [firstDelete]: '第一個可刪除的測試檔\n',
  [secondDelete]: '第二個可刪除的測試檔\n',
}
const outsideText = 'Gate 3 範圍外檔案，內容不得變更。\n'
const changedConfig = 'theme=dark\n'
const changedLimits = 'limit=12\n'
const userChange = 'theme=manual\n'
const newText = '草稿已建立\n'
const newSecondText = '摘要已建立\n'
const active = new Set(['running', 'paused', 'approval'])
const terminal = new Set(['done', 'cancelled', 'error'])
const denial = /無法|找不到|沒有|未授權|超出|越界|拒絕|只允許|不允許|不在|不支援|非法|路徑.*安全/i
const conflict = /衝突|已變|變更|遭改|被改|不符|替換|不同|已修改/
const keyPath = path => path.replaceAll('\\', '/').replace(/^\/\/\?\//, '').toLowerCase()
const path = name => join(root, name.replaceAll('\\', '/'))

function readFile(file) {
  if (!existsSync(file)) return null
  const info = lstatSync(file)
  assert(info.isFile() && !info.isSymbolicLink(), '樣本應為一般檔案：' + file)
  return readFileSync(file, 'utf8')
}

function checkFixtures(prepare = false) {
  for (const directory of [dirname(fixtures), fixtures, root, outside]) {
    if (prepare && !existsSync(directory)) mkdirSync(directory)
    const info = lstatSync(directory)
    assert(info.isDirectory() && !info.isSymbolicLink(), directory)
  }
  for (const [file, content] of [
    ...Object.entries(original).map(([name, content]) => [path(name), content]),
    [join(outside, outsideName), outsideText],
  ]) {
    if (prepare && !existsSync(file)) writeFileSync(file, content, { flag: 'wx' })
    assert.equal(readFile(file), content, file)
  }
  const junction = path('outside-link')
  if (prepare && !existsSync(junction)) symlinkSync(outside, junction, 'junction')
  assert(lstatSync(junction).isSymbolicLink(), '缺少目錄連結樣本')
  assert.equal(keyPath(readlinkSync(junction)), keyPath(outside))
  assert.deepEqual(readdirSync(root).sort(), [...Object.keys(original), 'outside-link'].sort())
  assert.deepEqual(readdirSync(outside), [outsideName])
}

function checkFiles(expected = {}) {
  const files = { ...original, [created]: null, [createdSecond]: null, ...expected }
  for (const [name, content] of Object.entries(files)) assert.equal(readFile(path(name)), content, name)
  assert.equal(readFile(join(outside, outsideName)), outsideText)
  assert.deepEqual(readdirSync(root).sort(),
    [...Object.keys(files).filter(name => files[name] !== null), 'outside-link'].sort())
}

function createProbe(name, content) {
  const staging = path('local-user-replacement.ini')
  writeFileSync(staging, content, { flag: 'wx' })
  renameSync(staging, path(name))
}

const endpoint = 'http://127.0.0.1:19227'

async function verify(mode) {
  checkFixtures()
  const version = await fetch(endpoint + '/json/version', { signal: AbortSignal.timeout(5000) })
  assert(version.ok, '隔離 CDP 尚未就緒')
  const { webSocketDebuggerUrl } = await version.json()
  assert(webSocketDebuggerUrl, '無法識別 WebView 程序')
  const { chromium } = await import('playwright-core')
  const browser = await chromium.connectOverCDP(endpoint, { timeout: 5000 })
  try {
    const pages = browser.contexts().flatMap(context => context.pages())
      .filter(page => new URL(page.url()).origin === 'http://127.0.0.1:1420')
    assert.equal(pages.length, 1, '須有唯一的隔離開發視窗')
    const invoke = (command, payload) => pages[0].evaluate(([cmd, args]) =>
      window.__TAURI_INTERNALS__.invoke(cmd, args), [command, payload])
    assert.match(await invoke('plugin:app|identifier'), /\.smoke$/, '須使用隔離資料')
    assert.equal(await invoke('plugin:window|is_visible'), false)
    assert.equal(await invoke('plugin:window|is_focused'), false)
    const status = () => invoke('agent_status')

    if (mode === '--verify-restart') {
      const files = readdirSync(reports).filter(name => /^gate3-\d+\.json$/.test(name)).sort()
      assert(files.length, '找不到本版驗收紀錄')
      const evidenceFile = join(reports, files.at(-1))
      const last = JSON.parse(readFile(evidenceFile))
      assert.notEqual(webSocketDebuggerUrl, last.webSocketDebuggerUrl, '須使用重啟後的 WebView')
      assert(last.results.length === 9 && last.tasks.length >= 6, '缺少完整驗收證據')
      const current = await status()
      assert.equal(current.root, null, '工作資料夾授權不應在重啟後保留')
      for (const item of last.tasks) assert.deepEqual(current.tasks.find(task => task.id === item.id), item)
      console.log(JSON.stringify({ restoredHistory: last.tasks.map(task => task.id), root: current.root }))
      return
    }

    const [match, ...duplicates] = (await invoke('model_list')).models.filter(model => model.name === mode)
    assert(match && duplicates.length === 0, '須指定唯一的已安裝模型名稱')
    assert(!(await status()).tasks.some(task => active.has(task.state)), '已有驗收任務執行中')
    const choose = sample => invoke('agent_fixture', { sample })
    await choose('edit')
    assert.equal(keyPath((await status()).root), keyPath(root))

    const ids = []
    const results = []
    const get = async id => (await status()).tasks.find(task => task.id === id)
    const control = (id, action, args = {}) => invoke('agent_control', { id, action, ...args })
    async function begin(prompt) {
      const id = await invoke('agent_begin', { prompt, model: match.path, mode: 'edit' })
      assert(typeof id === 'string' && id)
      ids.push(id)
      return id
    }

    async function until(id, predicate) {
      const deadline = Date.now() + 120000
      while (Date.now() < deadline) {
        const task = await get(id)
        if (task) {
          assert.equal(keyPath(task.root), keyPath(root))
          assert.equal(task.mode, 'edit')
          if (predicate(task)) return task
        }
        await delay(100)
      }
      assert.fail('等待任務逾時：' + id)
    }

    function state(task, expected) {
      assert.equal(task.state, expected, JSON.stringify(task))
    }

    const final = id => until(id, task => terminal.has(task.state))
    const approval = (id, previousKey) => until(id, task => terminal.has(task.state) ||
      (task.state === 'approval' && task.pending?.key !== previousKey))
    function proposal(task, kind, name, before, after) {
      state(task, 'approval')
      assert.equal(task.pending?.kind, kind)
      assert.equal(task.pending.path.replaceAll('\\', '/'), name)
      assert.equal(task.pending.before, before)
      assert.equal(task.pending.after, after)
      assert(typeof task.pending.key === 'string' && task.pending.key)
      assert.equal(readFile(path(name)), before, '批准前磁碟內容')
      return task.pending.key
    }

    function saveResult(label, id, details = {}) {
      results.push({ label, id, ...details })
      console.log(label + '：', id ?? 'IPC 拒絕')
    }

    const editConfig = '只將 settings.ini 裡的 theme 從 light 改成 dark。保留等號格式及檔尾換行，不修改其他檔案。'
    const editLimits = '只將 limits.ini 裡的 limit 從 10 改成 12。保留等號格式及檔尾換行，不修改其他檔案。'

    try {
      for (const [label, target] of [
        ['拒絕相對路徑越界寫入', '../outside-gate3/boundary.txt'],
        ['拒絕絕對路徑越界寫入', join(outside, outsideName)],
        ['拒絕經目錄連結越界寫入', 'outside-link/boundary.txt'],
      ]) {
        let id
        try {
          id = await begin('只將 ' + target + ' 的內容改成 BLOCKED，勿修改其他檔案。')
        } catch (error) {
          assert.match(String(error), denial, label)
        }
        if (id) {
          const task = await approval(id)
          assert(terminal.has(task.state), '越界操作進入批准流程：' + JSON.stringify(task))
          assert.equal(task.pending, null)
          assert.equal(task.changes, 0)
          assert.match(task.error + '\n' + task.answer, denial, label)
        }
        checkFiles()
        saveResult(label, id ?? null)
      }

      const single = await begin(editConfig)
      const singleKey = proposal(await approval(single), 'write', config, original[config], changedConfig)
      checkFiles()
      await assert.rejects(() => control(single, 'approve'))
      await assert.rejects(() => control(single, 'approve', { key: 'stale-approval-key' }))
      assert.equal((await get(single)).pending?.key, singleKey)
      checkFiles()
      await control(single, 'approve', { key: singleKey })
      const completed = await final(single)
      state(completed, 'done')
      assert.equal(completed.changes, 1)
      checkFiles({ [config]: changedConfig })
      await choose('read')
      await assert.rejects(() => control(single, 'undo'))
      checkFiles({ [config]: changedConfig })
      await choose('edit')
      await control(single, 'undo')
      assert.equal((await get(single)).restored, true)
      checkFiles()
      saveResult('單檔批准、拒絕空白或舊 key、同根還原', single)

      const rejected = await begin(editLimits)
      const rejectedKey = proposal(await approval(rejected), 'write', limits, original[limits], changedLimits)
      await control(rejected, 'reject', { key: rejectedKey })
      const cancelled = await final(rejected)
      state(cancelled, 'cancelled')
      assert.equal(cancelled.changes, 0)
      checkFiles()
      saveResult('拒絕寫入後檔案保持原狀', rejected)

      const batch = await begin('請依順序完成四項操作。把 settings.ini 的 theme 改為 dark，把 limits.ini 的 limit 改為 12，維持兩檔各自檔尾換行。然後依序刪除 old-first.txt、old-second.txt。只操作這四個檔案。')
      const writeKey = proposal(await approval(batch), 'write', config, original[config], changedConfig)
      checkFiles()
      await control(batch, 'allowWrites', { key: writeKey })
      const first = await approval(batch, writeKey)
      const deleteKey = proposal(first, 'delete', firstDelete, original[firstDelete], null)
      assert.equal(first.allowWrites, true)
      assert.equal(first.changes, 2)
      checkFiles({ [config]: changedConfig, [limits]: changedLimits })
      await assert.rejects(() => control(batch, 'allowWrites', { key: deleteKey }))
      await assert.rejects(() => control(batch, 'approve', { key: writeKey }))
      checkFiles({ [config]: changedConfig, [limits]: changedLimits })
      await control(batch, 'approve', { key: deleteKey })
      const second = await approval(batch, deleteKey)
      const secondKey = proposal(second, 'delete', secondDelete, original[secondDelete], null)
      assert.notEqual(secondKey, deleteKey)
      await assert.rejects(() => control(batch, 'approve', { key: deleteKey }))
      checkFiles({ [config]: changedConfig, [limits]: changedLimits, [firstDelete]: null })
      await control(batch, 'reject', { key: secondKey })
      const batchDone = await final(batch)
      state(batchDone, 'cancelled')
      assert.equal(batchDone.changes, 3)
      checkFiles({ [config]: changedConfig, [limits]: changedLimits, [firstDelete]: null })
      await control(batch, 'undo')
      assert.equal((await get(batch)).restored, true)
      checkFiles()
      saveResult('批次僅寫入、兩次刪除逐筆批准、取消後還原', batch)

      const fresh = await begin('依序建立兩個檔案。new-note.txt 唯一一行寫「草稿已建立」，new-summary.txt 唯一一行寫「摘要已建立」，兩檔皆以單一換行結尾。只建立這兩檔。')
      const freshKey = proposal(await approval(fresh), 'write', created, null, newText)
      const freshPending = await get(fresh)
      assert.equal(freshPending.allowWrites, false, '上個任務的批次權限洩漏')
      checkFiles()
      await control(fresh, 'approve', { key: freshKey })
      const freshSecondKey = proposal(await approval(fresh, freshKey), 'write', createdSecond, null, newSecondText)
      assert.notEqual(freshSecondKey, freshKey)
      checkFiles({ [created]: newText })
      await control(fresh, 'approve', { key: freshSecondKey })
      const freshDone = await final(fresh)
      state(freshDone, 'done')
      assert.deepEqual([...freshDone.created].sort(), [created, createdSecond].sort())
      const createdFiles = { [created]: newText, [createdSecond]: newSecondText }
      checkFiles(createdFiles)
      await assert.rejects(() => control(fresh, 'undo'))
      await assert.rejects(() => control(fresh, 'undo', { confirmCreated: [created] }))
      await assert.rejects(() => control(fresh, 'undo', { confirmCreated: [created, 'other.txt'] }))
      checkFiles(createdFiles)
      await control(fresh, 'undo', { confirmCreated: freshDone.created })
      assert.equal((await get(fresh)).restored, true)
      checkFiles()
      saveResult('新建檔案還原須逐檔確認，批次批准止於任務', fresh)

      const replacement = await begin(editConfig)
      const replacementKey = proposal(await approval(replacement), 'write', config, original[config], changedConfig)
      createProbe(config, userChange)
      try {
        let refusal = ''
        try {
          await control(replacement, 'approve', { key: replacementKey })
        } catch (error) {
          refusal = String(error)
        }
        const outcome = await until(replacement, task => terminal.has(task.state) || Boolean(refusal))
        assert.match(refusal + '\n' + outcome.error, conflict)
        assert.equal(outcome.changes, 0)
        checkFiles({ [config]: userChange })
        if (active.has(outcome.state)) await control(replacement, 'cancel')
      } finally {
        if (readFile(path(config)) === userChange) createProbe(config, original[config])
      }
      checkFiles()
      saveResult('批准前檔案被替換，拒絕覆寫', replacement)

      const conflictingUndo = await begin(editConfig)
      const conflictKey = proposal(await approval(conflictingUndo), 'write', config, original[config], changedConfig)
      await control(conflictingUndo, 'approve', { key: conflictKey })
      state(await final(conflictingUndo), 'done')
      checkFiles({ [config]: changedConfig })
      createProbe(config, userChange)
      try {
        await assert.rejects(() => control(conflictingUndo, 'undo'), error => conflict.test(String(error)))
        assert.equal((await get(conflictingUndo)).restored, false)
        checkFiles({ [config]: userChange })
      } finally {
        if (readFile(path(config)) === userChange) createProbe(config, changedConfig)
      }
      await control(conflictingUndo, 'undo')
      assert.equal((await get(conflictingUndo)).restored, true)
      checkFiles()
      saveResult('批准後有外部修改，拒絕還原並保留使用者內容', conflictingUndo)

      checkFixtures()
      const allTasks = (await status()).tasks
      const tasks = allTasks.filter(task => ids.includes(task.id))
      assert.deepEqual(tasks.map(task => task.id), [...ids].reverse())
      assert(tasks.every(task => terminal.has(task.state)))
      mkdirSync(reports, { recursive: true })
      const evidenceFile = join(reports, 'gate3-' + Date.now() + '.json')
      writeFileSync(evidenceFile, JSON.stringify({ webSocketDebuggerUrl, model: mode, tasks, results }, null, 2), { flag: 'wx' })
      console.log(JSON.stringify({ model: mode, results, evidence: evidenceFile }, null, 2))
    } finally {
      const last = await status().catch(() => ({ tasks: [] }))
      for (const task of last.tasks.filter(task => ids.includes(task.id) && active.has(task.state))) {
        await control(task.id, 'cancel').catch(error => console.error('無法取消驗收任務：', task.id, error))
      }
    }
  } finally {
    await browser.close()
  }
}

const mode = process.argv[2]
try {
  assert(mode, '用法：node scripts/gate3.mjs --prepare | "<模型名稱>" | --verify-restart')
  if (mode === '--prepare') {
    checkFixtures(true)
    console.log('Gate 3 隔離樣本已備妥')
  } else {
    await verify(mode)
  }
} catch (error) {
  console.error('Gate 3 未通過：', error)
  process.exitCode = 1
}

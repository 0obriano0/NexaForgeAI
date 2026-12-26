import assert from 'node:assert/strict'
import fs from 'node:fs'
import { dirname, join } from 'node:path'
import { setTimeout as wait } from 'node:timers/promises'
import { fileURLToPath } from 'node:url'
import { chromium } from 'playwright-core'

const modelKind = process.argv[2]
assert(['gemma', 'qwen'].includes(modelKind), '用法：node scripts/regression-060.mjs gemma|qwen')
const project = fileURLToPath(new URL('../', import.meta.url))
const fixtures = join(project, '.cache', 'agent-fixtures')
const reports = join(project, 'docs', 'testing', '0.7.0')
const review = join(project, 'claude', 'reviews', 'v051-evidence', 'csv')
const active = new Set(['running', 'paused', 'approval'])
const keyPath = value => value.replaceAll('\\', '/').replace(/\/+$/, '').toLowerCase()
const lineCount = text => text ? text.split('\n').length - Number(text.endsWith('\n')) : 0
const original = Object.fromEntries(['一月.csv', '二月.csv'].map(name => [name, fs.readFileSync(join(review, name), 'utf8')]))
const stamp = Date.now()

function rows(text) {
  const lines = text.trimEnd().split(/\r?\n/)
  assert.equal(lines[0], '編號,品名,庫存')
  return lines.slice(1).map((text, index) => {
    const fields = text.split(',')
    assert.equal(fields.length, 3, '驗收樣本應有三欄')
    const [id, name, quantity] = fields
    assert.match(id, /^K\d+$/)
    assert.match(quantity, /^\d+$/)
    return { id, name, quantity, line: index + 2 }
  })
}

const february = rows(original['二月.csv'])
const march = '編號,品名,庫存\r\n' + february.slice(1).map((row, index) =>
  [row.id, row.name, index === 0 ? Number(row.quantity) + 11 : row.quantity].join(',')).join('\r\n') + '\r\n'
const invalid = original['二月.csv'].trimEnd() + '\n' +
  [february[0].id, february[0].name, february[0].quantity].join(',') + '\n'

function differences(leftText, rightText) {
  const left = new Map(rows(leftText).map(row => [row.id, row]))
  const right = new Map(rows(rightText).map(row => [row.id, row]))
  return [...new Set([...left.keys(), ...right.keys()])].sort().flatMap(id => {
    const before = left.get(id)
    const after = right.get(id)
    if (before && after && before.name === after.name && before.quantity === after.quantity) return []
    return [{ id, before, after }]
  })
}

function checkCsv(answer, files) {
  const names = Object.keys(files)
  const actual = answer.split(/\r?\n/).filter(line => /^-\s*(新增|刪除|異動)\s/.test(line))
  const expected = []
  for (let index = 1; index < names.length; index++) {
    const beforeName = names[index - 1]
    const afterName = names[index]
    const [added, removed, changed] = [new Set(), new Set(), new Set()]
    for (const { id, before, after } of differences(files[beforeName], files[afterName])) {
      const left = before && (before.name + ' | ' + before.quantity)
      const right = after && (after.name + ' | ' + after.quantity)
      if (!before) {
        added.add(id)
        expected.push('- 新增 ' + id + ' | ' + right + '（' + afterName + ':' + after.line + '）')
      } else if (!after) {
        removed.add(id)
        expected.push('- 刪除 ' + id + ' | ' + left + '（' + beforeName + ':' + before.line + '）')
      } else {
        changed.add(id)
        expected.push('- 異動 ' + id + ' | ' + left + ' → ' + right + '（' +
          beforeName + ':' + before.line + '、' + afterName + ':' + after.line + '）')
      }
    }
    assert(answer.includes(beforeName + ' → ' + afterName + '，新增 ' + added.size +
      '／刪除 ' + removed.size + '／異動 ' + changed.size), '異動數量或比對方向不符')
  }
  assert.deepEqual(actual.sort(), expected.sort(), '新增、刪除或前後值有增漏')
  assert.doesNotMatch(answer, /無法比對|無法比較|缺少資料|沒有[^。\n]{0,35}的內容|cannot compare/i)
}

function verifyFiles(root, files) {
  const dir = fs.lstatSync(root)
  assert(dir.isDirectory() && !dir.isSymbolicLink(), root)
  assert.deepEqual(fs.readdirSync(root).sort(), Object.keys(files).sort())
  for (const [name, contents] of Object.entries(files)) {
    const path = join(root, name)
    const file = fs.lstatSync(path)
    assert(file.isFile() && !file.isSymbolicLink() && file.nlink === 1, name)
    assert(fs.readFileSync(path).equals(Buffer.from(contents)), name + ' 位元組不符')
  }
}

const insertBefore = '本節結束，請移交下一班。'
const insertAfter = '新增交接事項：核對備品清單。'
const insertOriginal = Array.from({ length: 520 }, (_, i) => i === 259 ? insertBefore :
  '第 ' + (i + 1) + ' 筆，每班按時交接，保留簽收紀錄與原有流程。').join('\r\n') + '\r\n'
const oldWord = '區域標記：北港舊代碼'
const newWord = '區域標記：北港新代碼'
const replaceOriginal = Array.from({ length: 448 }, (_, i) => i % 32 === 16 ?
  '第 ' + (i + 1) + ' 筆，' + oldWord + '，其他欄位保持原樣。' :
  '第 ' + (i + 1) + ' 筆，這是獨立的作業記錄，所有備註都需要保留。').join('\n') + '\n'
assert.equal(replaceOriginal.split(oldWord).length - 1, 14)
assert.equal(rows(original['一月.csv']).length, february.length)
assert(february.length >= 220 && rows(march).length !== february.length)
assert(['before', 'after'].every(field => differences(original['一月.csv'], original['二月.csv'])
  .some(change => !change[field])), '原始樣本必須包含新增與刪除')

const cases = [
  { name: '同列數錯位比對', files: original, prompt: '按第一欄編號比對一月.csv、二月.csv 的庫存，列出全部新增、刪除及異動，標明前後值與來源。' },
  { name: '異列數三檔比對', files: { ...original, '三月.csv': march }, prompt: '依一月.csv、二月.csv、三月.csv 的順序逐份比對，以第一欄編號對齊，列出每組所有新增、刪除及異動，標明前後值與來源。' },
  { name: '不能比較時標明部分完成', partial: true, files: { ...original, '二月.csv': invalid }, prompt: '比對一月.csv 和二月.csv，依第一欄編號列出新增、刪除與異動。' },
  { name: '長文件插入一行後還原', files: { '交接.md': insertOriginal }, target: '交接.md',
    expected: insertOriginal.replace(insertBefore, insertBefore + '\r\n' + insertAfter),
    prompt: '只在交接.md 中「' + insertBefore + '」後插入獨立一行「' + insertAfter + '」，保持其他內容、CRLF 與檔尾不變。' },
  { name: '取代十四處後還原', files: { '區域.md': replaceOriginal }, target: '區域.md',
    expected: replaceOriginal.replaceAll(oldWord, newWord),
    prompt: '在區域.md 將每一處完全相同的「' + oldWord + '」取代為「' + newWord + '」，共 14 處。其他字元及換行保持原樣。' },
]

function deadline(promise, end) {
  let timer
  const timeout = new Promise((_, reject) => {
    timer = setTimeout(() => reject(Error('等待隔離任務逾時')), Math.max(0, end - Date.now()))
  })
  return Promise.race([promise, timeout]).finally(() => clearTimeout(timer))
}

const browser = await chromium.connectOverCDP('http://127.0.0.1:19227', { timeout: 5000 })
try {
  const pages = browser.contexts().flatMap(context => context.pages())
    .filter(page => new URL(page.url()).origin === 'http://127.0.0.1:1420')
  assert.equal(pages.length, 1, '須有唯一隔離開發視窗')
  const call = (name, params) => pages[0].evaluate(([cmd, args]) =>
    window.__TAURI_INTERNALS__.invoke(cmd, args), [name, params])
  assert.match(await call('plugin:app|identifier'), /\.smoke$/)
  assert.equal(await call('plugin:window|is_visible'), false)
  assert.equal(await call('plugin:window|is_focused'), false)
  for (const dir of [dirname(fixtures), fixtures]) {
    const info = fs.lstatSync(dir)
    assert(info.isDirectory() && !info.isSymbolicLink(), dir)
  }
  const models = (await call('model_list')).models.filter(model =>
    model.name.startsWith(modelKind === 'gemma' ? 'Gemma' : 'Qwen4'))
  assert.equal(models.length, 1, '須有唯一已安裝的指定模型')
  const [model] = models
  const status = () => call('agent_status')
  const control = (id, action, key) => call('agent_control', { id, action, key })
  const results = []

  for (const [index, test] of cases.entries()) {
    const sample = 'bench-' + modelKind + '-' + stamp + '-A0' + (index + 1)
    const root = join(fixtures, sample)
    const started = Date.now()
    const end = started + 600000
    let id, task, reason = null, approval = null, restored = false
    try {
      assert(!(await deadline(status(), end)).tasks.some(task => active.has(task.state)), '隔離桌面仍有任務')
      fs.mkdirSync(root)
      for (const [name, text] of Object.entries(test.files)) fs.writeFileSync(join(root, name), text, { flag: 'wx' })
      assert.equal(keyPath(await deadline(call('agent_fixture', { sample }), end)), keyPath(root))
      id = await deadline(call('agent_begin', { prompt: test.prompt, model: model.path, mode: test.target ? 'edit' : 'read' }), end)
      const next = async () => {
        for (;;) {
          await deadline(wait(250), end)
          const current = (await deadline(status(), end)).tasks.find(task => task.id === id)
          assert(current && keyPath(current.root) === keyPath(root))
          if (current.state !== 'running') return current
        }
      }
      task = await next()
      verifyFiles(root, test.files)
      for (const [name, text] of Object.entries(test.files)) {
        assert(task.sources.includes(name + ':1–' + lineCount(text)), '缺少完整來源：' + name)
      }
      if (test.target) {
        assert.equal(task.state, 'approval', task.error || task.answer)
        assert(!task.execution && task.pending?.kind === 'write' && task.pending.key && task.queue.length === 0)
        assert.equal(task.pending.path, test.target)
        assert.equal(task.pending.before, test.files[test.target])
        assert.equal(task.pending.after, test.expected)
        approval = { path: task.pending.path, before: task.pending.before, after: task.pending.after }
        await deadline(control(id, 'approve', task.pending.key), end)
        task = await next()
        assert.equal(task.state, 'done', task.error || task.answer)
        verifyFiles(root, { ...test.files, [test.target]: test.expected })
        await deadline(control(id, 'undo'), end)
        task = await next()
        assert.equal(task.restored, true)
        assert(task.restoredFiles.includes(test.target))
        verifyFiles(root, test.files)
        restored = true
      } else if (test.partial) {
        assert.equal(task.state, 'partial', task.answer)
        const opening = task.answer.trimStart().split(/\r?\n\r?\n/, 1)[0]
        assert.match(opening, /^未完整處理/)
        assert(opening.includes('二月.csv'))
        assert.match(opening, /重複/)
      } else {
        assert.equal(task.state, 'done', task.error || task.answer)
        checkCsv(task.answer, test.files)
      }
    } catch (error) {
      reason = String(error.message || error)
      if (id && (!task || active.has(task.state))) {
        await deadline(control(id, 'cancel'), Date.now() + 5000).catch(cancelError => {
          reason += '\n取消失敗：' + String(cancelError.message || cancelError)
        })
      }
    }
    results.push({ name: test.name, sample, id: id ?? null, pass: reason === null, reason,
      seconds: (Date.now() - started) / 1000, state: task?.state ?? null, answer: task?.answer ?? null,
      sources: task?.sources ?? [], approval, restored })
    console.log(test.name, reason === null ? '通過' : '失敗', reason ?? '')
  }
  fs.mkdirSync(reports, { recursive: true })
  const path = join(reports, 'regression-060-' + modelKind + '-' + stamp + '.json')
  fs.writeFileSync(path, JSON.stringify({ model: model.name, results }, null, 2) + '\n', { flag: 'wx' })
  console.log('驗收證據：', path)
  if (results.some(result => !result.pass)) process.exitCode = 1
} finally {
  await browser.close()
}

import assert from 'node:assert/strict'
import fs from 'node:fs'
import { createHash } from 'node:crypto'
import { basename, dirname, isAbsolute, join } from 'node:path'
import { setTimeout as wait } from 'node:timers/promises'
import { fileURLToPath } from 'node:url'
import { chromium } from 'playwright-core'

const project = fileURLToPath(new URL('../', import.meta.url))
const fixtures = join(project, '.cache', 'agent-fixtures')
const reports = join(project, 'docs', 'testing', '0.6.0')
const raw = fs.readFileSync(new URL('agent-medium-cases.mjs', import.meta.url), 'utf8').replaceAll('\r\n', '\n')
const digest = createHash('sha256').update(raw).digest('hex').toUpperCase()
assert.equal(digest, '192F1A7A471DB0F0A1F479C3437A544471BB1F6DF0964BC8E3B556B05FA12B8C')
const { default: cases } = await import('data:text/javascript;base64,' + Buffer.from(raw).toString('base64'))
assert.deepEqual(cases.map(test => test.id), ['M01', 'M02', 'M03', 'M04', 'M05', 'M06'])
const stamp = Date.now()
const active = new Set(['running', 'approval', 'paused'])
const keyPath = path => path.replaceAll('\\', '/').replace(/\/+$/, '').toLowerCase()
const lineCount = text => text ? text.split('\n').length - Number(text.endsWith('\n')) : 0

function directory(path) {
  const info = fs.lstatSync(path)
  assert(info.isDirectory() && !info.isSymbolicLink(), path)
}

function regularFile(path) {
  const info = fs.lstatSync(path)
  assert(info.isFile() && !info.isSymbolicLink() && info.nlink === 1, path)
}

for (const dir of [dirname(fixtures), fixtures, dirname(dirname(reports)), dirname(reports)]) directory(dir)
fs.mkdirSync(reports, { recursive: true })
directory(reports)

function verifyFiles(root, test, modified) {
  directory(root)
  assert.deepEqual(fs.readdirSync(root).sort(), Object.keys(test.files).sort(), '工作目錄檔案清單有變更')
  for (const [name, original] of Object.entries(test.files)) {
    const path = join(root, name)
    regularFile(path)
    const expected = modified && name === test.target ? test.expected : original
    assert(fs.readFileSync(path).equals(Buffer.from(expected)), name + ' 的位元組與預期不同')
  }
}

function verifyCommand(task, test, root, runCount) {
  assert(test.id === 'M05' && test.command === 'python test_charges.py')
  assert.equal(task.command, test.command)
  assert.equal(task.attempts, runCount)
  assert.equal(keyPath(task.execution.cwd), keyPath(root))
  assert(typeof task.execution.key === 'string' && task.execution.key)
  const [exe, ...args] = [...task.execution.command.matchAll(/"([^"]*)"|([^\s"]+)/g)]
    .map(match => match[1] ?? match[2])
  assert(exe && isAbsolute(exe) && basename(exe).toLowerCase() === 'python.exe', task.execution.command)
  const rendered = ['"' + exe + '"', ...args.map(arg => /\s/.test(arg) ? '"' + arg + '"' : arg)].join(' ')
  assert.equal(task.execution.command, rendered, '預覽含未核對的參數字元')
  assert.deepEqual(args.slice(0, -1), ['-E', '-s', '-B', '-X', 'utf8'])
  assert.equal(keyPath(args.at(-1)), keyPath(join(root, 'test_charges.py')))
  assert(!keyPath(exe).startsWith(keyPath(root) + '/'), '不得以樣本內的程式充當 Python')
}

function verifyAnswer(test, task, exits) {
  const answer = task.answer.split(/\n+\s*(?:讀取來源|引用來源)[：:]/, 1)[0]
  if (test.id === 'M01') {
    const dates = [...answer.matchAll(/\b\d{4}-\d{2}-\d{2}\b/g)].map(match => match[0])
    assert.deepEqual([...new Set(dates)].sort(), test.expected.map(row => row[2]).sort(), '待辦期限有增漏')
    const entries = test.expected.map(([, name, date, action]) => {
      assert(answer.includes(name) && answer.includes(date) && answer.includes(action), '缺少待辦：' + name)
      return [name, date, action]
    })
    for (const entry of entries) {
      const spans = entry.map(field => [answer.indexOf(field), field.length])
      const section = answer.slice(Math.min(...spans.map(([offset]) => offset)),
        Math.max(...spans.map(([offset, length]) => offset + length)))
      assert(entries.filter(other => other !== entry).every(other => !other.some(field => section.includes(field))),
        '待辦姓名、期限及內容未正確配對：' + entry[0])
    }
  }
  if (test.id === 'M02') {
    const skus = [...answer.matchAll(/\bP\d{3}\b/gi)].map(match => match[0].toUpperCase())
    const expected = test.expected.map(([sku]) => 'P' + String(sku).padStart(3, '0'))
    assert.deepEqual([...new Set(skus)].sort(), expected.sort(), 'SKU 有增漏')
    for (const [sku, before, after] of test.expected) {
      const name = 'P' + String(sku).padStart(3, '0')
      const row = answer.split('\n').find(line => new RegExp('\\b' + name + '\\b', 'i').test(line))
      const tail = row.slice(row.toUpperCase().indexOf(name) + name.length).split(/\bP\d{3}\b/i, 1)[0]
      const numbers = [...tail.matchAll(/\b\d+\b/g)].map(match => Number(match[0]))
      assert.deepEqual(numbers.slice(0, 2), [before, after], name + ' 的前值、後值不符')
    }
  }
  if (test.id === 'M05') {
    assert(exits.length === 2 && exits[0] !== 0 && exits[1] === 0, '需要先失敗，再以同一命令成功')
    assert.equal(task.exitCode, 0)
    assert.match(task.output, /(?:^|\r?\n)PASS(?:\r?\n|$)/)
  }
  if (test.id === 'M06') {
    const [code, file, line] = test.expected
    assert(answer.includes(code), '缺少正確驗收代號')
    const inAnswer = task.answer.includes(file) &&
      (new RegExp('第\\s*' + line + '\\s*行|行號[：:\\s*]*' + line + '\\b').test(task.answer) ||
       task.answer.includes(file + ':' + line))
    assert(inAnswer || task.sources.includes(file + ':' + line), '缺少精確來源行號')
  }
}

function coverage(task, test) {
  const required = Object.entries(test.files).map(([name, text]) => name + ':1–' + lineCount(text))
  const sources = Array.isArray(task?.sources) ? task.sources : []
  const missing = required.filter(reference => !sources.includes(reference))
  return { required, sources, missing, missedReadReportedDone: task?.state === 'done' && missing.length > 0 }
}

function bounded(promise, deadline) {
  assert(Date.now() < deadline, '單題超過 600 秒')
  let timer
  const timeout = new Promise((_, reject) => {
    timer = setTimeout(() => reject(Error('單題超過 600 秒')), deadline - Date.now())
  })
  return Promise.race([promise, timeout]).finally(() => clearTimeout(timer))
}

const browser = await chromium.connectOverCDP('http://127.0.0.1:19227', { timeout: 5000 })
try {
  const pages = browser.contexts().flatMap(context => context.pages())
    .filter(page => new URL(page.url()).origin === 'http://127.0.0.1:1420')
  assert.equal(pages.length, 1, '須有唯一的隔離開發視窗')
  const call = (command, args) => pages[0].evaluate(([cmd, params]) =>
    window.__TAURI_INTERNALS__.invoke(cmd, params), [command, args])
  const status = () => call('agent_status')
  const control = (id, action, key) => call('agent_control', { id, action, key })
  const assertIdle = async () => assert(!(await status()).tasks.some(task => active.has(task.state)),
    '隔離應用程式仍有未完成的 Agent 任務')
  assert.match(await call('plugin:app|identifier'), /\.smoke$/)
  for (const label of ['is_visible', 'is_focused']) assert.equal(await call('plugin:window|' + label), false)
  await assertIdle()

  async function run(kind, model, test, index) {
    const sample = 'bench-' + kind + '-' + stamp + '-A' + String(index + 1).padStart(2, '0')
    const root = join(fixtures, sample)
    const inputBytes = Object.values(test.files).reduce((total, text) => total + Buffer.byteLength(text), 0)
    const exits = []
    let task, id, reason = null, applied = false, approvedRuns = 0, answerCheckPassed = false
    let start = Date.now()
    try {
      await assertIdle()
      fs.mkdirSync(root)
      for (const [name, source] of Object.entries(test.files)) {
        assert.equal(basename(name), name)
        fs.writeFileSync(join(root, name), source, { flag: 'wx' })
      }
      start = Date.now()
      const deadline = start + 600000
      const time = promise => bounded(promise, deadline)
      const selected = await time(call('agent_fixture', { sample }))
      assert.equal(keyPath(selected), keyPath(root))
      id = await time(call('agent_begin', {
        prompt: test.prompt, model, mode: test.command ? 'check' : test.target ? 'edit' : 'read',
        command: test.command, timeoutSeconds: 30,
      }))
      for (;;) {
        await time(wait(220))
        task = (await time(status())).tasks.find(current => current.id === id)
        assert(task, '找不到已建立的任務')
        assert.equal(keyPath(task.root), keyPath(root))
        if (task.exitCode != null && task.attempts > exits.length) exits.push(task.exitCode)
        if (task.state === 'running') continue
        if (task.state !== 'approval') break
        verifyFiles(root, test, applied)
        if (task.pending) {
          assert(test.target && !applied && !task.execution && task.pending.kind === 'write')
          assert.equal(task.pending.path, test.target)
          assert.equal(task.pending.before, test.files[test.target])
          assert.equal(task.pending.after, test.expected)
          assert(Array.isArray(task.queue) && task.queue.length === 0, '有未核對的其他修改')
          assert(typeof task.pending.key === 'string' && task.pending.key)
          if (test.command) assert(approvedRuns === 1 && exits.length === 1 && exits[0] !== 0)
          await time(control(id, 'approve', task.pending.key))
          applied = true
        } else {
          assert(task.execution && approvedRuns === Number(applied))
          verifyCommand(task, test, root, approvedRuns)
          await time(control(id, 'execute', task.execution.key))
          approvedRuns++
        }
      }

      verifyFiles(root, test, applied)
      if (task.state === 'partial') {
        const header = (task.answer ?? '').trimStart().split(/\r?\n/, 1)[0]
        assert.match(header, /未|部分|缺|略過|無法/, '部分完成的回答頂端未提示缺漏')
        const names = coverage(task, test).missing.map(source => source.split(':', 1)[0])
        if (names.length) {
          const opening = task.answer.trimStart().split(/\r?\n/).slice(0, names.length + 2).join('\n')
          assert(names.every(name => opening.includes(name)), '部分完成的回答開頭未列全缺漏檔案')
        }
        assert.fail('部分完成，未達通過標準')
      }
      assert.equal(task.state, 'done', task.error || task.state)
      const checked = coverage(task, test)
      assert.deepEqual(checked.missing, [], '已完成但缺少完整讀取範圍')
      assert.equal(applied, Boolean(test.target), '未完成指定修改')
      verifyAnswer(test, task, exits)
      answerCheckPassed = true
    } catch (error) {
      reason = String(error.message || error).replaceAll(root, '[樣本]')
      if (id && (!task || active.has(task.state))) {
        try {
          await bounded(control(id, 'cancel'), Date.now() + 5000)
        } catch (cancelError) {
          reason += '\n無法取消：' + String(cancelError.message || cancelError)
        }
      }
    }
    return {
      id: test.id, taskId: id ?? null, sample, seconds: (Date.now() - start) / 1000,
      pass: reason === null, reason, state: task?.state ?? null, inputBytes,
      answer: task?.answer?.replaceAll(root, '[樣本]') ?? null, output: task?.output ?? null,
      exits, answerCheckPassed, ...coverage(task, test),
    }
  }

  const catalog = (await call('model_list')).models
  const plans = [['gemma', 'Gemma'], ['qwen', 'Qwen4']].map(([kind, prefix]) => {
    const matches = catalog.filter(model => model.name.startsWith(prefix))
    assert.equal(matches.length, 1, '須有一個已安裝的 ' + prefix + ' 模型')
    return [kind, matches[0]]
  })
  const reviews = new Set(['M01', 'M02', 'M06'])
  let anyFive = false
  let missedRead = false
  for (const [kind, model] of plans) {
    await assertIdle()
    await call('engine_stop')
    const path = join(reports, 'medium-' + kind + '-' + stamp + '.json')
    const scores = []
    // Exclusive path keeps all prior runs and preserves completed cases if interrupted.
    const fd = fs.openSync(path, 'wx')
    fs.closeSync(fd)
    const save = () => {
      regularFile(path)
      fs.writeFileSync(path, JSON.stringify({ model: model.name, digest, scores,
        semanticReview: scores.filter(score => reviews.has(score.id)).map(score => score.id) }, null, 2) + '\n')
    }
    try {
      for (const [index, test] of cases.entries()) {
        const result = await run(kind, model.path, test, index)
        scores.push(result)
        save()
        console.log(model.name, result.id, result.seconds.toFixed(2), result.pass, result.reason ?? '')
      }
      anyFive ||= scores.filter(score => score.pass).length >= 5
      missedRead ||= scores.some(score => score.missedReadReportedDone)
    } finally {
      await assertIdle()
      await call('engine_stop')
    }
  }
  if (!anyFive || missedRead) process.exitCode = 1
} finally {
  await browser.close()
}

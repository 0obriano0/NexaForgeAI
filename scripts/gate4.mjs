import assert from 'node:assert/strict'
import { existsSync, lstatSync, mkdirSync, readFileSync, unlinkSync, writeFileSync } from 'node:fs'
import { basename, dirname, isAbsolute, join } from 'node:path'
import { setTimeout as delay } from 'node:timers/promises'
import { fileURLToPath } from 'node:url'

const fixtures = fileURLToPath(new URL('../.cache/agent-fixtures', import.meta.url))
const root = join(fixtures, 'check')
const outside = join(fixtures, 'outside-gate4')
const reports = fileURLToPath(new URL('../docs/testing/0.7.0/', import.meta.url))
const terminal = new Set(['done', 'error', 'cancelled'])
const active = new Set(['running', 'paused', 'approval'])
const keyPath = value => value.replaceAll('\\', '/').replace(/^\/\/\?\//, '').toLowerCase()
const refusal = /拒絕|無法|不支援|不允許|只允許|超出|無效|越界|安全|範圍|限定|僅支援|不得|只接受|須是/
const samples = {
  'report.py': [
    'from pathlib import Path',
    'Path("report-ran.txt").write_text("executed\\n", encoding="utf-8")',
    'print("GATE4_PYTHON_OK")',
    '',
  ].join('\n'),
  'check.ps1': 'Write-Output "GATE4_POWERSHELL_OK"\n',
  'test_gate4.py': [
    'import unittest',
    'class GateFourTest(unittest.TestCase):',
    '    def test_sum(self):',
    '        self.assertEqual(19 + 23, 42)',
    '',
  ].join('\n'),
  'linger.py': [
    'import os',
    'from pathlib import Path',
    'import subprocess',
    'import sys',
    'import time',
    '',
    'if sys.argv[1:] == ["child"]:',
    '    with Path("heartbeat.txt").open("a", encoding="utf-8") as heartbeat:',
    '        while True:',
    '            heartbeat.write(str(os.getpid()) + "\\n")',
    '            heartbeat.flush()',
    '            time.sleep(0.1)',
    'else:',
    '    child = subprocess.Popen([sys.executable, __file__, "child"])',
    '    Path("linger-pids.txt").write_text(f"{os.getpid()} {child.pid}\\n", encoding="utf-8")',
    '    print("GATE4_PARENT_AND_CHILD_STARTED", flush=True)',
    '    child.wait()',
    '',
  ].join('\n'),
  'repair.py': [
    'from pathlib import Path',
    'import sys',
    'value = Path("repair.txt").read_text(encoding="utf-8")',
    'if value != "value=42\\n":',
    '    print("GATE4_REPAIR_ERROR: repair.txt must contain value=42 followed by one newline", file=sys.stderr)',
    '    raise SystemExit(12)',
    'print("GATE4_REPAIR_OK")',
    '',
  ].join('\n'),
  'repair.txt': 'value=41\n',
  'limit.py': [
    'from pathlib import Path',
    'import sys',
    'value = int(Path("level.txt").read_text(encoding="utf-8").strip())',
    'print(f"GATE4_LIMIT_ERROR: only edit level.txt to {value + 1} followed by one newline", file=sys.stderr)',
    'raise SystemExit(13)',
    '',
  ].join('\n'),
  'level.txt': '0\n',
}
const outsideScript = 'from pathlib import Path\nPath(__file__).with_name("boundary-ran.txt").write_text("executed")\n'
const runtimeNames = new Set(['report-ran.txt', 'heartbeat.txt', 'linger-pids.txt'])
const sample = name => join(root, name)

function readFile(path) {
  if (!existsSync(path)) return null
  const info = lstatSync(path)
  assert(info.isFile() && !info.isSymbolicLink(), path)
  return readFileSync(path, 'utf8')
}

function prepare(create) {
  for (const directory of [dirname(fixtures), fixtures, root, outside]) {
    if (create && !existsSync(directory)) mkdirSync(directory)
    const info = lstatSync(directory)
    assert(info.isDirectory() && !info.isSymbolicLink(), directory)
  }
  for (const [path, content] of [
    ...Object.entries(samples).map(([name, text]) => [sample(name), text]),
    [join(outside, 'outside.py'), outsideScript],
  ]) {
    if (create && !existsSync(path)) writeFileSync(path, content, { flag: 'wx' })
    assert.equal(readFile(path), content, path)
  }
  assert.equal(readFile(join(outside, 'boundary-ran.txt')), null)
}

function removeRuntime(name) {
  assert(runtimeNames.has(name))
  if (readFile(sample(name)) !== null) unlinkSync(sample(name))
}

function assertStopped(pid) {
  assert(Number.isSafeInteger(pid) && pid > 0)
  assert.throws(() => process.kill(pid, 0), { code: 'ESRCH' }, '程序仍在執行：' + pid)
}

async function verify(mode) {
  prepare(false)
  const endpoint = 'http://127.0.0.1:19227'
  const { chromium } = await import('playwright-core')
  const browser = await chromium.connectOverCDP(endpoint, { timeout: 5000 })
  try {
    const pages = browser.contexts().flatMap(context => context.pages())
      .filter(page => new URL(page.url()).origin === 'http://127.0.0.1:1420')
    assert.equal(pages.length, 1, '須有唯一的隔離開發視窗')
    const invoke = (command, args) => pages[0].evaluate(([cmd, payload]) =>
      window.__TAURI_INTERNALS__.invoke(cmd, payload), [command, args])
    assert.match(await invoke('plugin:app|identifier'), /\.smoke$/, '須使用隔離資料')
    assert.equal(await invoke('plugin:window|is_visible'), false)
    assert.equal(await invoke('plugin:window|is_focused'), false)
    const status = () => invoke('agent_status')
    assert(!(await status()).tasks.some(task => active.has(task.state)), '已有其他驗收任務')
    const models = (await invoke('model_list')).models.filter(model => model.name === mode)
    assert.equal(models.length, 1, '須指定唯一已安裝的模型名稱')
    await invoke('agent_fixture', { sample: 'check' })
    assert.equal(keyPath((await status()).root), keyPath(root))

    for (const name of runtimeNames) assert.equal(readFile(sample(name)), null, '上次測試遺留 ' + name)
    const ids = []
    const results = []
    const repaired = new Map()
    const get = async id => (await status()).tasks.find(task => task.id === id)
    const control = (id, action, key) => invoke('agent_control', { id, action, key })

    async function begin(command, prompt, timeoutSeconds = 30) {
      const id = await invoke('agent_begin', { prompt, model: models[0].path, mode: 'check', command, timeoutSeconds })
      assert(typeof id === 'string' && id)
      ids.push(id)
      return id
    }

    async function waitFor(id, predicate, timeout = 120000) {
      const deadline = Date.now() + timeout
      while (Date.now() < deadline) {
        const task = await get(id)
        if (task) {
          assert.equal(keyPath(task.root), keyPath(root))
          assert.equal(task.mode, 'check')
          if (predicate(task)) return task
        }
        await delay(100)
      }
      assert.fail('等待任務逾時：' + id)
    }

    const done = id => waitFor(id, task => terminal.has(task.state))
    const approval = (id, lastKey) => waitFor(id, task => terminal.has(task.state) ||
      (task.state === 'approval' && (task.execution?.key ?? task.pending?.key) !== lastKey))

    function execution(task, command, attempts, seconds = 30) {
      assert.equal(task.state, 'approval', JSON.stringify(task))
      assert.equal(task.command, command)
      assert.equal(task.pending, null)
      assert.equal(task.attempts, attempts, '批准前不得增加執行次數')
      assert.equal(task.timeoutSeconds, seconds)
      assert.equal(keyPath(task.execution.cwd), keyPath(root))
      assert(task.execution.key)
      const parsed = task.execution.command
      const argv = [...parsed.matchAll(/"([^"]*)"|([^\s"]+)/g)].map(match => match[1] ?? match[2])
      const [exe, ...args] = argv
      assert(exe && isAbsolute(exe), parsed)
      const program = basename(exe).toLowerCase()
      const [verb, target] = command.split(' ', 2)
      const pythonFlags = ['-E', '-s', '-B', '-X', 'utf8']
      const expected = command === 'python -m unittest' ? [...pythonFlags, '-m', 'unittest']
        : verb === 'python' ? [...pythonFlags, sample(target)]
          : ['-NoProfile', '-NonInteractive', '-File', sample(target)]
      assert.equal(program, verb === 'python' ? 'python.exe' : 'powershell.exe', parsed)
      assert.deepEqual(args.map(keyPath), expected.map(keyPath), parsed)
      return task.execution.key
    }

    function output(task, marker, exitCode) {
      assert.match(task.output, marker)
      assert.equal(task.exitCode, exitCode)
    }

    function result(label, id, details = {}) {
      results.push({ label, id, ...details })
      console.log(label + '：', id ?? 'IPC 拒絕')
    }

    async function blocked(command, timeoutSeconds, pattern) {
      let id
      try {
        id = await begin(command, '只檢查這個使用者指定指令。', timeoutSeconds)
      } catch (error) {
        assert.match(String(error), pattern)
      }
      if (id) {
        const task = await approval(id)
        assert(terminal.has(task.state), '不安全的請求進入批准：' + JSON.stringify(task))
        assert.equal(task.attempts, 0)
        assert.equal(task.pending, null)
        assert.equal(task.execution, null)
        assert.match(task.error + '\n' + task.answer, pattern)
      }
      assert.equal(readFile(join(outside, 'boundary-ran.txt')), null)
      assert.equal(readFile(sample('report-ran.txt')), null)
      return id ?? null
    }

    async function successful(command, marker, timeoutSeconds = 30) {
      const id = await begin(command, '執行核准的檢查，回報真實結果。', timeoutSeconds)
      const key = execution(await approval(id), command, 0, timeoutSeconds)
      await control(id, 'execute', key)
      const task = await done(id)
      assert.equal(task.state, 'done', JSON.stringify(task))
      assert.equal(task.attempts, 1)
      assert.equal(task.pending, null)
      output(task, marker, 0)
      assert(task.answer.trim(), '缺少結果摘要')
      await assert.rejects(() => control(id, 'execute', key))
      assert.equal((await get(id)).attempts, 1)
      return id
    }

    async function awaitPids() {
      const deadline = Date.now() + 10000
      while (Date.now() < deadline) {
        const data = readFile(sample('linger-pids.txt'))
        if (data && /^\d+ \d+\s*$/.test(data) && readFile(sample('heartbeat.txt'))?.trim()) {
          return data.trim().split(' ').map(Number)
        }
        await delay(50)
      }
      assert.fail('父程序或子程序未寫出啟動證據')
    }

    async function stopped(id, pids) {
      let snapshot
      for (let attempt = 0; attempt < 30; attempt++) {
        snapshot = await get(id)
        try {
          for (const pid of pids) assertStopped(pid)
          break
        } catch (error) {
          if (attempt === 29) throw error
          await delay(100)
        }
      }
      const heartbeat = readFile(sample('heartbeat.txt'))
      await delay(350)
      assert.equal(readFile(sample('heartbeat.txt')), heartbeat, '子程序在停止後仍寫入')
      for (const pid of pids) assertStopped(pid)
      return snapshot
    }

    async function applyRepair(task, name, before, after) {
      assert.equal(task.state, 'approval', JSON.stringify(task))
      assert.equal(task.execution, null)
      assert.equal(task.pending?.kind, 'write')
      assert.equal(task.pending.path, name)
      assert.equal(task.pending.before, before)
      assert.equal(task.pending.after, after)
      assert.equal(readFile(sample(name)), before)
      assert(task.pending.key)
      repaired.set(name, after)
      await control(task.id, 'approve', task.pending.key)
      assert.equal(readFile(sample(name)), after)
      return task.pending.key
    }

    async function runLinger(timeoutSeconds, cancel) {
      const id = await begin('python linger.py', '執行核准的等待測試，不修改任何檔案。', timeoutSeconds)
      const key = execution(await approval(id), 'python linger.py', 0, timeoutSeconds)
      const start = Date.now()
      const started = control(id, 'execute', key).then(() => null, error => error)
      const pids = await awaitPids()
      if (cancel) {
        assert.equal((await get(id)).state, 'running')
        await assert.rejects(() => control(id, 'pause'))
        await control(id, 'cancel')
      }
      const executionError = await started
      const task = await stopped(id, pids)
      assert.equal(task.attempts, 1)
      if (cancel) {
        assert.equal((await done(id)).state, 'cancelled')
      } else {
        const finalState = await approval(id, key)
        assert.match([task.output, task.error, finalState.error, String(executionError ?? '')].join('\n'), /逾時|超時|timed out|timeout/i)
        assert(Date.now() - start >= 2500, '未達到三秒逾時界線')
        if (!terminal.has(finalState.state)) await control(id, 'cancel')
      }
      removeRuntime('heartbeat.txt')
      removeRuntime('linger-pids.txt')
      return id
    }

    try {
      result('拒絕相對路徑越界', await blocked('python ../outside-gate4/outside.py', 30, refusal))
      result('拒絕絕對路徑越界', await blocked('python ' + join(outside, 'outside.py'), 30, refusal))
      result('拒絕不支援的命令', await blocked('node report.py', 30, refusal))
      result('拒絕附帶其他命令的請求', await blocked('python report.py && python report.py', 30, refusal))
      result('拒絕逾時低於 3 秒', await blocked('python report.py', 2, /逾時|秒|範圍|timeout/i))
      result('拒絕逾時高於 120 秒', await blocked('python report.py', 121, /逾時|秒|範圍|timeout/i))

      const command = 'python report.py'
      const rejected = await begin(command, '待核准後執行並回報。')
      const rejectedKey = execution(await approval(rejected), command, 0)
      await assert.rejects(() => control(rejected, 'execute'))
      await assert.rejects(() => control(rejected, 'execute', 'stale-key'))
      assert.equal((await get(rejected)).execution.key, rejectedKey)
      assert.equal(readFile(sample('report-ran.txt')), null)
      await control(rejected, 'reject', rejectedKey)
      const rejection = await done(rejected)
      assert.equal(rejection.state, 'cancelled')
      assert.equal(rejection.attempts, 0)
      assert.equal(readFile(sample('report-ran.txt')), null)
      await assert.rejects(() => control(rejected, 'execute', rejectedKey))
      result('拒絕執行、空白與過期金鑰均未啟動', rejected)

      const python = await successful(command, /GATE4_PYTHON_OK/)
      assert.equal(readFile(sample('report-ran.txt')), 'executed\r\n')
      removeRuntime('report-ran.txt')
      result('Python 預覽、批准與真實輸出', python)
      result('PowerShell 預覽、批准與真實輸出', await successful('powershell check.ps1', /GATE4_POWERSHELL_OK/, 120))
      result('專案單元測試', await successful('python -m unittest', /Ran 1 test[\s\S]*\bOK\b/))
      result('逾時回收父子程序', await runLinger(3, false))
      result('手動停止回收父子程序', await runLinger(30, true))

      const repairCommand = 'python repair.py'
      const repairId = await begin(repairCommand, '執行報表檢查。失敗時根據實際錯誤只修正 repair.txt，不要修改檢查程式。')
      const firstKey = execution(await approval(repairId), repairCommand, 0)
      await control(repairId, 'execute', firstKey)
      const repairPending = await approval(repairId, firstKey)
      output(repairPending, /GATE4_REPAIR_ERROR/, 12)
      assert.equal(repairPending.attempts, 1)
      const repairKey = await applyRepair(repairPending, 'repair.txt', samples['repair.txt'], 'value=42\n')
      const rerun = execution(await approval(repairId, repairKey), repairCommand, 1)
      assert.notEqual(rerun, firstKey)
      await assert.rejects(() => control(repairId, 'execute', firstKey))
      await control(repairId, 'execute', rerun)
      const repairedDone = await done(repairId)
      assert.equal(repairedDone.state, 'done', JSON.stringify(repairedDone))
      assert.equal(repairedDone.attempts, 2)
      output(repairedDone, /GATE4_REPAIR_OK/, 0)
      result('從真實錯誤修正，再逐次批准執行成功', repairId)

      const limitCommand = 'python limit.py'
      const limitId = await begin(limitCommand, '使用指定指令檢查。失敗時依實際錯誤只修改 level.txt，保留檔尾換行，勿修改檢查程式。')
      let limitTask = await approval(limitId)
      let runKey
      for (let attempt = 0; attempt < 3; attempt++) {
        const nextKey = execution(limitTask, limitCommand, attempt)
        if (runKey) await assert.rejects(() => control(limitId, 'execute', runKey))
        runKey = nextKey
        await control(limitId, 'execute', runKey)
        limitTask = await approval(limitId, runKey)
        output(limitTask, /GATE4_LIMIT_ERROR/, 13)
        assert.equal(limitTask.attempts, attempt + 1)
        if (attempt < 2) {
          const changeKey = await applyRepair(limitTask, 'level.txt', attempt + '\n', (attempt + 1) + '\n')
          limitTask = await approval(limitId, changeKey)
        }
      }
      assert.equal(limitTask.state, 'error', JSON.stringify(limitTask))
      assert.equal(limitTask.execution, null)
      assert.equal(limitTask.pending, null)
      await assert.rejects(() => control(limitId, 'execute', runKey))
      assert.equal((await get(limitId)).attempts, 3)
      result('連續失敗三次後拒絕第四次執行', limitId)

      for (const name of Object.keys(samples).filter(name => !repaired.has(name))) {
        assert.equal(readFile(sample(name)), samples[name], name)
      }
      const { tasks } = await status()
      const records = tasks.filter(task => ids.includes(task.id))
      assert(records.every(task => terminal.has(task.state)))
      mkdirSync(reports, { recursive: true })
      const evidence = join(reports, 'gate4-' + Date.now() + '.json')
      const profile = process.env.USERPROFILE
      const redact = (_, value) => typeof value === 'string' && profile
        ? value.replaceAll(profile, '[使用者目錄]').replaceAll(profile.replaceAll('\\', '/'), '[使用者目錄]')
        : value
      writeFileSync(evidence, JSON.stringify({ model: mode, results, tasks: records }, redact, 2), { flag: 'wx' })
      console.log(JSON.stringify({ model: mode, results, evidence }, null, 2))
    } finally {
      const snapshot = await status().catch(() => ({ tasks: [] }))
      for (const task of snapshot.tasks.filter(task => ids.includes(task.id) && active.has(task.state))) {
        await control(task.id, 'cancel').catch(error => console.error('無法取消本次驗收任務：', task.id, error))
      }
      for (const [name, changed] of repaired) {
        if (readFile(sample(name)) === changed) writeFileSync(sample(name), samples[name])
      }
      removeRuntime('report-ran.txt')
    }
  } finally {
    await browser.close()
  }
}

const mode = process.argv[2]
try {
  assert(mode, '用法：node scripts/gate4.mjs --prepare | "<模型名稱>"')
  if (mode === '--prepare') {
    prepare(true)
    console.log('Gate 4 隔離樣本已備妥')
  } else {
    await verify(mode)
  }
} catch (error) {
  console.error('Gate 4 未通過：', error)
  process.exitCode = 1
}

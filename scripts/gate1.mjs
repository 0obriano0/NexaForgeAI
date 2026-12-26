import assert from 'node:assert/strict'
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs'
import { fileURLToPath } from 'node:url'
import { chromium } from 'playwright-core'

const samplePath = name => fileURLToPath(new URL('../.cache/gate1/' + name, import.meta.url))
const markers = {
  'sample.txt': 'LANTERN-4827',
  'sample.md': 'MAPLE-2631',
  'sample.csv': 'RIVER-3154',
  'sample.py': 'CEDAR-6248',
  'sample.pdf': 'ORBIT-5293',
  'sample.docx': 'BIRCH-7416',
}

async function main() {
  const modelName = process.argv[2]
  assert(modelName, '用法：node scripts/gate1.mjs "<已安裝的模型名稱>"')
  for (const name of [...Object.keys(markers), 'long.txt', 'scan.pdf']) {
    assert(existsSync(samplePath(name)), '請先用 scripts/gate1-fixtures.py 產生樣本：' + name)
  }

  const browser = await chromium.connectOverCDP('http://127.0.0.1:19227', { timeout: 5000 })
  try {
    const pages = browser.contexts().flatMap(context => context.pages()).filter(page =>
      new URL(page.url()).origin === 'http://127.0.0.1:1420')
    assert.equal(pages.length, 1, '需要唯一的隔離開發視窗')
    const page = pages[0]
    const invoke = (command, payload) => page.evaluate(([cmd, args]) =>
      window.__TAURI_INTERNALS__.invoke(cmd, args), [command, payload])
    assert.match(await invoke('plugin:app|identifier'), /\.smoke$/, '需要隔離資料庫')
    assert.equal(await invoke('plugin:window|is_visible'), false)
    assert.equal(await invoke('plugin:window|is_focused'), false)

    const readFixtures = () => invoke('attachment_fixture')
    const files = await readFixtures()
    assert.equal(files.length, Object.keys(markers).length)
    for (const [name, marker] of Object.entries(markers)) {
      const file = files.find(item => item.name === name)
      assert(file, '缺少樣本 ' + name)
      assert(file.text.includes(marker), '擷取內容缺少 ' + marker)
      assert(Number.isSafeInteger(file.total) && file.total >= [...file.text].length)
      assert.match(file.notice, /\S/)
    }

    async function withFixture(name, replacement, check) {
      const original = readFileSync(samplePath(name))
      try {
        writeFileSync(samplePath(name), readFileSync(samplePath(replacement)))
        await check()
      } finally {
        writeFileSync(samplePath(name), original)
      }
    }

    let longFile
    await withFixture('sample.txt', 'long.txt', async () => {
      longFile = (await readFixtures()).find(file => file.name === 'sample.txt')
      assert(longFile?.text.startsWith('BEGIN-LONG'))
      assert(!longFile.text.includes('END-LONG'))
      assert.equal(longFile.total, [...readFileSync(samplePath('long.txt'), 'utf8')].length)
      assert([...longFile.text].length < longFile.total)
      assert.match(longFile.notice, /範圍|前.{0,20}字|截斷|部分|已讀|第\s*1\s*至/)
    })
    await withFixture('sample.pdf', 'scan.pdf', async () => {
      const result = await readFixtures().catch(error => String(error))
      if (typeof result === 'string') {
        assert.match(result, /掃描|無文字|讀不到文字|無法擷取.*文字|沒有.*文字/)
      } else {
        const scan = result.find(file => file.name === 'sample.pdf')
        assert(scan)
        assert.equal(scan.text.trim(), '')
        assert.match(scan.notice, /掃描|無文字|讀不到文字|無法擷取.*文字|沒有.*文字/)
      }
    })

    const unapproved = await invoke('attachment_drop', { paths: [samplePath('sample.txt')] })
      .catch(error => String(error))
    if (typeof unapproved === 'string') assert.match(unapproved, /授權|拖|來源|檔案/)
    else assert.deepEqual(unapproved, [])

    const matches = (await invoke('model_list')).models.filter(model => model.name === modelName)
    assert.equal(matches.length, 1, '請指定唯一的已安裝模型名稱')
    const model = matches[0]
    const id = await invoke('chat_put', { node: {
      id: 0, kind: 'chat', title: 'Gate 1 ' + new Date().toISOString(), parent: null,
      model: model.path, prompt: null, thinking: false,
    } })
    const history = chatId => invoke('chat_messages', { id: chatId })
    // 由 debug fixture 取得 Rust 已授權的結果，再交給正式聊天 store 組裝。
    // 原生挑檔與檔案總管拖放另做實機驗證。
    const chat = (action, args = {}) => page.evaluate(async ({ action, args }) => {
      const { useChats } = await import('/src/stores/chats.ts')
      const store = useChats()
      if (action === 'open') {
        await store.reload()
        await store.open(args.id)
      } else if (action === 'prepare') {
        store.draft = args.question
        store.attachments = (args.files ?? []).map(file => ({
          ...file, offset: 0, start: 0, length: [...file.text].length,
        }))
      } else if (action === 'send') {
        await store.send()
      } else if (action === 'fork') {
        assertBranch(await store.forkMessage(args.messageId, args.regenerate))
      }
      return { id: store.currentId, draft: store.draft, issue: store.attachmentIssue,
        error: store.error, files: store.attachments.map(file => file.name) }

      function assertBranch(ok) {
        if (!ok) throw Error(store.error || '未建立分支')
      }
    }, { action, args })
    const transcript = messages => messages.map(({ role, content, reasoning, finish, error }) =>
      ({ role, content, reasoning, finish, error }))
    async function send(question, attachments = []) {
      const prepared = await chat('prepare', { question, files: attachments })
      assert.equal(prepared.issue, '')
      const state = await chat('send')
      assert.equal(state.error, '')
      const response = (await history(state.id)).at(-1)
      assert.equal(response.role, 'assistant')
      assert.equal(response.finish, 'stop')
      return response.content
    }

    assert.equal((await chat('open', { id })).id, id)
    const first = '請只回答 sample.txt 中標為識別碼的值。'
    const firstFile = files.find(file => file.name === 'sample.txt')
    const answer = await send(first, [firstFile])
    assert.match(answer, /LANTERN-4827/i)
    assert.doesNotMatch(answer, /MANGO-9999/i)

    const second = '請只回答數字 16。'
    await send(second)
    const original = await history(id)
    assert.deepEqual(original.map(message => message.role), ['user', 'assistant', 'user', 'assistant'])
    assert.match(original[0].content, /不可信/)
    assert.match(original[0].content, /LANTERN-4827/)

    const repeatId = (await chat('fork', { messageId: original[2].id, regenerate: true })).id
    assert.notEqual(repeatId, id)
    const repeated = await history(repeatId)
    assert.deepEqual(transcript(repeated.slice(0, 2)), transcript(original.slice(0, 2)))
    assert.equal(repeated[2].content, second)
    assert.equal(repeated[3].finish, 'stop')

    await chat('open', { id })
    const editing = await chat('fork', { messageId: original[0].id, regenerate: false })
    const editId = editing.id
    assert(![id, repeatId].includes(editId))
    assert.deepEqual(await history(editId), [])
    assert.equal(editing.draft, first)
    assert.deepEqual(editing.files, ['sample.txt'])
    const edited = '請只回答數字 25。'
    await send(edited)
    assert.equal((await history(editId))[0].content, edited)
    await assert.rejects(() => invoke('chat_fork', { id, messageId: original[3].id }))
    assert.deepEqual(await history(id), original)

    const before = await history(editId)
    let rejected = await chat('prepare', { question: '請讀取長檔。', files: [longFile] })
    assert.match(rejected.issue, /範圍|上下文/)
    const selected = { ...longFile, text: [...longFile.text].slice(0, 250).join('') }
    rejected = await chat('prepare', { question: '檢查上下文。'.repeat(10000), files: [selected] })
    assert.match(rejected.issue, /上下文/)
    await chat('send')
    assert.deepEqual(await history(editId), before)
    await chat('prepare', { question: '' })

    await page.reload()
    await page.getByRole('link', { name: '新對話', exact: true }).waitFor()
    assert.deepEqual(await history(id), original)
    assert.equal((await history(repeatId))[2].content, second)
    assert.equal((await history(editId))[0].content, edited)

    const report = JSON.stringify({ model: model.name, id, repeatId, editId,
      formats: Object.keys(markers), answer, passed: true,
      manual: ['實際挑檔與拖放', '附件送出範圍提示', '重產及編輯按鈕', '720×520 視窗', '重開程式', '桌面與商店回歸'],
    }, null, 2)
    const dir = new URL('../docs/testing/0.7.1/', import.meta.url)
    mkdirSync(dir, { recursive: true })
    writeFileSync(new URL('gate1-' + Date.now() + '.json', dir), report + '\n', { flag: 'wx' })
    console.log(report)
  } finally {
    await browser.close()
  }
}

main().catch(error => {
  console.error('Gate 1 未通過：', error)
  process.exitCode = 1
})

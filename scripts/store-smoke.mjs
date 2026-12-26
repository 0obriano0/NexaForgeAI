// Read-only checks against a hidden development WebView. No download confirmation.
import { chromium } from 'playwright-core'
import assert from 'node:assert/strict'
import { mkdirSync, mkdtempSync } from 'node:fs'

const browser = await chromium.connectOverCDP('http://127.0.0.1:19227')
try {
  const page = browser.contexts()[0].pages().find(p => new URL(p.url()).origin === 'http://127.0.0.1:1420')
  assert(page)
  const call = (cmd, args) => page.evaluate(([cmd,args]) => window.__TAURI_INTERNALS__.invoke(cmd,args),[cmd,args])
  assert.match(await call('plugin:app|identifier'), /\.smoke$/)
  assert.equal(await call('plugin:window|is_visible'),false)
  assert.equal(await call('plugin:window|is_focused'),false)
  const cdp = await page.context().newCDPSession(page)
  const key = name => page.getByRole('button',{name,exact:true})
  mkdirSync('docs/testing/0.7.1', {recursive:true})
  const root = mkdtempSync('docs/testing/0.7.1/store-') + '/'
  console.log('驗收證據：', root)
  const errors = []
  page.on('pageerror',e=>errors.push(e.message))
  const size = (width,height) => cdp.send('Emulation.setDeviceMetricsOverride',{width,height,deviceScaleFactor:1,mobile:false})
  const capture = async name => {
    await page.waitForTimeout(400)
    assert(await page.locator('main').evaluate(e => e.scrollWidth<=e.clientWidth+1))
    await page.screenshot({path:root+name+'.png'})
  }
  const before = await call('store_status')
  await size(1360,880)
  await page.goto('http://127.0.0.1:1420/#/store')
  await page.reload()
  await page.locator('.store-card').first().waitFor()
  const {offers} = await call('store_home')
  assert.equal(offers.length,await page.locator('.store-card').count())
  for(const o of offers.filter(o=>o.installed)) {
    const row=page.locator('article').filter({has:page.getByText(o.repo,{exact:true})})
    assert.equal(await row.getByText('已安裝',{exact:true}).count(),1)
    assert.equal(await row.getByRole('button',{name:'下載'}).count(),0)
  }
  await page.getByText(/Hugging Face 已連線|搜尋與下載需要連線/).first().waitFor({timeout:10000})
  await capture('normal')
  await size(720,520)
  await capture('small')
  await page.getByLabel('搜尋 Hugging Face').fill('Qwen3-8B')
  await key('搜尋').click()
  const card = page.locator('article').filter({has:page.getByText('Qwen/Qwen3-8B-GGUF',{exact:true})})
  await card.getByRole('button',{name:/其他壓縮版本/}).click({timeout:40000})
  const variant = card.locator('.store-variant').filter({has:key('下載')}).first()
  await variant.getByRole('button',{name:'下載'}).click()
  const dialog = page.getByRole('dialog')
  await dialog.waitFor()
  const content=await dialog.innerText()
  for(const term of ['https://huggingface.co/Qwen/','總大小','目的地','授權','可商用','引擎支援']) assert(content.includes(term))
  await capture('small-confirm')
  await dialog.getByRole('button',{name:'返回'}).click()
  await card.getByRole('button',{name:/收合其他壓縮版本/}).click()
  await size(1360,880)
  await page.getByLabel('搜尋 Hugging Face').scrollIntoViewIfNeeded()
  await page.locator('main, .store-page, .content').evaluateAll(nodes=>nodes.forEach(e=>e.scrollTo(0,0)))
  await capture('search')
  assert.deepEqual(await call('store_status'),before)
  assert.deepEqual(errors,[])
  await cdp.send('Emulation.clearDeviceMetricsOverride')
  console.log('Store OK',offers.length,'recommendations,',offers.filter(o=>o.installed).length,'installed. Confirmation dismissed, queue unchanged.')
} finally {await browser.close()}

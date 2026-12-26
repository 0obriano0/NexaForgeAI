// Connect only to the hidden Tauri test window on the local machine.
import { chromium } from 'playwright-core'
import assert from 'node:assert/strict'
import { writeFileSync, mkdirSync, mkdtempSync } from 'node:fs'
import { execFileSync } from 'node:child_process'
const browser = await chromium.connectOverCDP('http://127.0.0.1:19227')
try {
  const page = browser.contexts()[0].pages().find(p => new URL(p.url()).origin === 'http://127.0.0.1:1420')
  assert(page)
  mkdirSync('docs/testing/0.7.0', {recursive:true})
  const root = mkdtempSync('docs/testing/0.7.0/desktop-') + '/'
  console.log('驗收證據：', root)
  const errors = []
  page.on('pageerror', e => errors.push(e.message))
  page.setDefaultTimeout(5000)
  const cdp = await page.context().newCDPSession(page)
  const invoke = cmd => page.evaluate(cmd => window.__TAURI_INTERNALS__.invoke(cmd),cmd)
  const link = name => page.getByRole('link',{name,exact:true})
  const button = name => page.getByRole('button',{name,exact:true})
  const pages = []
  async function visit(name,title=name,dev=false) {
    await link(name).click()
    await page.getByRole('heading',{level:1,name:title,exact:true}).waitFor()
    if(dev) assert.match(await page.locator('main').innerText(),/開發中/)
    pages.push(title)
  }
  async function shot(name) {
    await page.waitForTimeout(400)
    const dims = await page.evaluate(()=> {
      const overflow = [...document.querySelectorAll('aside,nav,main,header,footer,.content,.section')].filter(e=>e.scrollWidth>e.clientWidth+1).map(e=>e.tagName)
      return {width:innerWidth,height:innerHeight,overflow}
    })
    console.log(name,dims)
    assert.deepEqual(dims.overflow,[])
    const {data} = await cdp.send('Page.captureScreenshot',{format:'png',captureBeyondViewport:true,
      clip:{x:0,y:0,width:dims.width,height:dims.height,scale:1}})
    writeFileSync(root+name+'.png',Buffer.from(data,'base64'))
  }
  await cdp.send('Emulation.clearDeviceMetricsOverride')
  assert.match(await invoke('plugin:app|identifier'), /\.smoke$/)
  assert.equal(await invoke('plugin:window|is_visible'),false)
  assert.equal(await invoke('plugin:window|is_focused'),false)
  await page.goto('http://127.0.0.1:1420/#/')
  await page.reload()
  await button('新增專案').waitFor()
  const before=await invoke('load_settings')
  await page.waitForFunction(()=> document.querySelector('.top-stats')?.innerText.includes('%'))
  await shot('workspace')
  await link('AI 對話').click()
  await page.locator('dialog[open]').waitFor()
  await button('取消').click()
  pages.push('AI 對話')
  for(const name of ['AI Agent','程式工作室']) {
    await visit(name,name,name!=='AI Agent')
    if(name==='AI Agent') await page.getByLabel('任務說明').waitFor()
    await visit('新對話')
  }
  await visit('搜尋')
  await page.getByLabel('搜尋對話').waitFor()
  await visit('創作工作室')
  for (const mode of ['image','edit','video','join','mesh','turntable']) {
    const control=page.getByTestId('studio-mode-'+mode)
    await control.click()
    assert.equal(await control.getAttribute('aria-pressed'),'true')
    pages.push(await control.innerText())
  }
  for(const name of ['語音工作室','工作流程']) {
    await visit('創作工作室')
    await visit(name,name,true)
  }
  await visit('知識庫','私人知識庫',false)
  await visit('執行中 0','任務管理',true)
  await page.locator('header .model').click()
  await page.getByRole('heading',{name:'已安裝模型',level:1}).waitFor()
  await visit('返回','任務管理')
  await visit('設定','一般設定')
  const interval=before.interval===1?2:1
  for(const value of [interval,before.interval]){
    await button(value+' 秒').click()
    await button('儲存設定').click()
    await page.getByText('設定已儲存').waitFor()
    assert.equal((await invoke('load_settings')).interval,value)
  }
  await visit('儲存位置')
  await page.locator('#modelDir').waitFor()
  await shot('settings')
  await page.locator('#modelDir').fill('relative')
  await button('儲存設定').click()
  await page.locator('[role=alert]').waitFor()
  await button('還原變更').click()
  assert.deepEqual(await invoke('load_settings'),before)
  for (const name of ['已安裝模型','模型商店','推理引擎','外掛中心']) await visit(name,name,name==='外掛中心')
  await visit('硬體監控')
  assert.equal(await page.locator('.metric strong:not(.missing)').count(),4)
  const samples = []
  for(let i=0;i<2;i++){
    const data=await invoke('hardware_snapshot')
    const smi=execFileSync('nvidia-smi.exe',['--query-gpu=name,memory.free','--format=csv,noheader'],{windowsHide:true,encoding:'utf8'}).trim()
    assert(smi.startsWith(data.gpuName))
    samples.push({time:new Date(),gpu:data.gpuName,cpu:data.cpuUsage,free:data.vramFree,smi})
    await page.waitForTimeout(1200)
  }
  await button('立即更新').click()
  await button('3 分').click()
  await button('CPU').click()
  assert.equal(await button('CPU').getAttribute('aria-pressed'),'false')
  await visit('返回','任務管理')
  await visit('新對話')
  await button('收合導覽列').click()
  await button('展開導覽列').click()
  await button('收合導覽列').waitFor()
  assert.deepEqual(await invoke('load_settings'),before)
  await cdp.send('Emulation.setDeviceMetricsOverride',{width:720,height:520,deviceScaleFactor:1,mobile:false})
  const bottom=await link('設定').boundingBox()
  assert(bottom.y>=0 && bottom.y+bottom.height<=520)
  assert.equal(await page.locator('nav').evaluate(e=>e.scrollTop),0)
  await shot('minimum')
  await visit('設定','一般設定')
  await visit('儲存位置')
  assert(await page.locator('main').evaluate(e=>e.scrollWidth<=e.clientWidth))
  await cdp.send('Emulation.clearDeviceMetricsOverride')
  assert.deepEqual(errors,[])
  writeFileSync(root+'checks.json',JSON.stringify({pages:[...new Set(pages)],bottom,samples,errors},null,2)+'\n')
  console.log('PASS')
} finally { await browser.close() }

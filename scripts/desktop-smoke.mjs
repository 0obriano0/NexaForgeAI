// Connect only to the local, hidden, explicitly launched test window.
import { chromium } from 'playwright-core'
import assert from 'node:assert/strict'
import { writeFileSync, mkdirSync } from 'node:fs'
import { execFileSync } from 'node:child_process'

const stage = process.argv[2]
assert(['capture', 'reopen', 'installed'].includes(stage))
const browser = await chromium.connectOverCDP('http://127.0.0.1:19227')
try {
  const page = browser.contexts()[0].pages().find(p =>
    new URL(p.url()).origin === (stage === 'installed' ? 'http://tauri.localhost' : 'http://127.0.0.1:1420'))
  assert(page, '找不到本機測試視窗')
  page.setDefaultTimeout(6000)
  const errors = []
  page.on('pageerror', e => errors.push(e.message))
  const cdp = await page.context().newCDPSession(page)
  const root = 'docs/testing/phase-1'
  mkdirSync(root,{ recursive:true })
  const invoke = command => page.evaluate(cmd => window.__TAURI_INTERNALS__.invoke(cmd),command)
  const nav = page.locator('nav a')
  const settings = () => nav.nth(15).click()
  const button = name => page.getByRole('button',{name,exact:true})
  const shot = async name => {
    await page.waitForTimeout(450)
    const layout = await page.evaluate(() => ['nav','main','header','footer','.content','.metrics','.row','.section'].flatMap(
      sel => [...document.querySelectorAll(sel)].filter(el => el.scrollWidth>el.clientWidth+1).map(()=>sel)))
    assert.deepEqual(layout,[])
    const dims = await page.evaluate(()=>[innerWidth,innerHeight,devicePixelRatio])
    console.log(name,dims)
    if (name === 'high-dpi' || name === 'compact') {
      const {data} = await cdp.send('Page.captureScreenshot',{format:'png',captureBeyondViewport:true,
        clip:{x:0,y:0,width:dims[0],height:dims[1],scale:1}})
      writeFileSync(root+'/'+name+'.png',Buffer.from(data,'base64'))
    } else await page.screenshot({path:root+'/'+name+'.png'})
  }
  await page.locator('h1').waitFor()
  assert.equal(await invoke('plugin:window|is_visible'),false)
  assert.equal(await invoke('plugin:window|is_focused'),false)
  await nav.first().click()
  await page.locator('.metric strong:not(.missing)').first().waitFor()
  const before = await invoke('load_settings')
  console.log(stage,before.interval)
  if (stage === 'capture') {
    const samples = []
    for (let i=0;i<3;i++) {
      const reading = await invoke('hardware_snapshot')
      const smi = execFileSync('nvidia-smi.exe',[
        '--query-gpu=name,utilization.gpu,temperature.gpu,memory.total,memory.free,memory.used',
        '--format=csv,noheader,nounits'],{encoding:'utf8',windowsHide:true}).trim()
      const windows = JSON.parse(execFileSync('powershell.exe',['-NoProfile','-NonInteractive','-Command',
        "$cpu=Get-CimInstance Win32_PerfFormattedData_PerfOS_Processor -Filter \"Name='_Total'\"; $os=Get-CimInstance Win32_OperatingSystem; [pscustomobject]@{cpu=$cpu.PercentProcessorTime;ramTotalKiB=$os.TotalVisibleMemorySize;ramFreeKiB=$os.FreePhysicalMemory} | ConvertTo-Json -Compress"],{encoding:'utf8',windowsHide:true}))
      for (const k of ['cpuUsage','gpuUsage','ramFree','ramTotal','vramTotal','vramFree']) assert(Number.isFinite(reading[k]),k)
      assert(!/remote/i.test(reading.gpuName))
      assert(smi.startsWith(reading.gpuName))
      samples.push({time:new Date().toISOString(),reading,smi,windows})
      await page.waitForTimeout(1500)
    }
    writeFileSync(root+'/hardware.json',JSON.stringify(samples,null,2)+'\n')
    await button('3 分').click()
    assert.equal(await button('3 分').getAttribute('aria-pressed'),'true')
    await button('1 分').click()
    await button('CPU').click()
    assert.equal(await button('CPU').getAttribute('aria-pressed'),'false')
    await button('CPU').click()
    await button('立即更新').click()
    await shot('home')
    await cdp.send('Emulation.setDeviceMetricsOverride',{width:800,height:600,deviceScaleFactor:1,mobile:false})
    await shot('compact')
    await cdp.send('Emulation.setDeviceMetricsOverride',{width:1280,height:850,deviceScaleFactor:2,mobile:false})
    await shot('high-dpi')
    await cdp.send('Emulation.clearDeviceMetricsOverride')
    assert.equal(await nav.count(),16)
    const pages = []
    for (let i=0;i<16;i++) {
      const title = await nav.nth(i).getAttribute('aria-label')
      await nav.nth(i).click()
      await page.getByRole('heading',{level:1,name:title,exact:true}).waitFor()
      if (![0,13,15].includes(i)) assert.match(await page.locator('main').innerText(),/開發中/)
      pages.push(title)
    }
    await shot('settings')
    await page.locator('form input').first().fill('relative')
    await button('儲存設定').click()
    await page.locator('[role=alert]').waitFor()
    assert.deepEqual(await invoke('load_settings'),before)
    await button('還原變更').click()
    await button('1 秒').click()
    await page.locator('form input').first().fill('E:\\NexaForgeData\\驗收 模型')
    await button('儲存設定').click()
    await page.getByText('設定已儲存').waitFor()
    const after = await invoke('load_settings')
    assert.equal(after.interval,1)
    assert.equal(after.modelDir,'E:\\NexaForgeData\\驗收 模型')
    writeFileSync('.cache/smoke.json',JSON.stringify({before,after,pages}))
    console.log(pages)
  } else if (stage === 'reopen') {
    const {readFileSync} = await import('node:fs')
    const saved = JSON.parse(readFileSync('.cache/smoke.json','utf8'))
    assert.deepEqual(before,saved.after)
    await settings()
    assert.equal(await page.locator('form input').first().inputValue(),before.modelDir)
    assert.equal(await button('1 秒').getAttribute('aria-pressed'),'true')
    await page.locator('form input').first().fill(saved.before.modelDir)
    await button(saved.before.interval+' 秒').click()
    await button('儲存設定').click()
    await page.getByText('設定已儲存').waitFor()
    assert.deepEqual(await invoke('load_settings'),saved.before)
    await button('收合導覽列').click()
    await button('展開導覽列').click()
    await button('收合導覽列').waitFor()
    writeFileSync(root+'/navigation.json',JSON.stringify({...saved,afterRestart:before,restored:true},null,2)+'\n')
  } else {
    assert.equal(await page.locator('.metric strong:not(.missing)').count(),4)
    await shot('installed')
    await settings()
    await page.locator('form').waitFor()
  }
  assert.deepEqual(errors,[])
  console.log('PASS',stage)
} finally {
  await browser.close()
}

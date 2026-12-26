// Uses the isolated, hidden debug application started by Start.cmd.
import {chromium} from 'playwright-core'
import assert from 'node:assert/strict'
import {spawn} from 'node:child_process'
import {once} from 'node:events'
import {setTimeout as wait} from 'node:timers/promises'
import fs from 'node:fs'
import {join,resolve} from 'node:path'
import cases from './agent-medium-cases.mjs'
const browser=await chromium.connectOverCDP('http://127.0.0.1:19227')
const p=browser.contexts().flatMap(c=>c.pages()).find(p=>p.url().startsWith('http://127.0.0.1:1420/'))
const call=(cmd,args)=>p.evaluate(([cmd,args])=>window.__TAURI_INTERNALS__.invoke(cmd,args),[cmd,args])
const cdp=await p.context().newCDPSession(p)
const button=name=>p.getByRole('button',{name,exact:true})
const detail=p.locator('.agent-detail')
const status=async()=> (await call('agent_status')).tasks[0]
const ensureIdle=async()=>assert(!(await call('agent_status')).tasks.some(t=>['approval','running','paused'].includes(t.state)))
const dir=resolve('.cache/agent-fixtures')
for(const d of [resolve('.cache'),dir])assert(!fs.lstatSync(d).isSymbolicLink()&&fs.statSync(d).isDirectory())
p.setDefaultTimeout(15000)
fs.mkdirSync('docs/testing/0.7.0',{recursive:true})
const reports=fs.mkdtempSync('docs/testing/0.7.0/desktop-agent-')
console.log('驗收證據：',reports)
let taskRoot,model
async function begin(files,prompt,mode){
  await ensureIdle()
  const sample='bench-'+(model.includes('Qwen4')?'qwen':'gemma')+'-'+Date.now()+'-A09'
  taskRoot=join(dir,sample)
  fs.mkdirSync(taskRoot)
  for(const [name,text] of Object.entries(files))fs.writeFileSync(join(taskRoot,name),text,{flag:'wx'})
  assert.equal(await call('agent_fixture',{sample}),taskRoot)
  await p.goto('http://127.0.0.1:1420/#/')
  await p.getByRole('link',{name:'AI Agent',exact:true}).click()
  await p.getByLabel('任務模式').selectOption(mode)
  await p.getByLabel('任務模型').selectOption(model)
  await p.getByLabel('任務說明').fill(prompt)
  await button('開始任務').click()
  await detail.getByText(prompt,{exact:true}).waitFor()
  await detail.locator('.agent-state:not([data-state="running"])').waitFor({timeout:150000})
  const task=await status()
  assert.equal(task.prompt,prompt)
  console.log(mode,task.state,task.error)
  return task
}
async function shot(selector,tag,width,height){
  await cdp.send('Emulation.setDeviceMetricsOverride',{width,height,deviceScaleFactor:1,mobile:false})
  await wait(350)
  await p.locator(selector).evaluate(el=>el.scrollIntoView({block:'center'}))
  await wait(450)
  assert(await p.locator('main').evaluate(n=>n.scrollWidth<=n.clientWidth+1))
  await p.screenshot({path:join(reports,tag+'.png')})
}
const get=name=>fs.readFileSync(join(taskRoot,name),'utf8')
const done=()=>detail.locator('[data-state="done"]').waitFor()
async function restore(name){
  await button('還原變更').click()
  await detail.locator('[aria-label="已還原檔案"]').getByText(name,{exact:true}).waitFor()
  assert((await status()).restored)
}
try{
  assert.match(await call('plugin:app|identifier'),/\.smoke$/)
  for(const k of ['is_visible','is_focused'])assert.equal(await call('plugin:window|'+k),false)
  model=(await call('model_list')).models.find(m=>m.name.startsWith(process.argv[3]==='qwen'?'Qwen4':'Gemma')).path
  if(!process.argv[2]||process.argv[2]==='diff'){
    const test=cases[2]
    const t=await begin(test.files,test.prompt,'edit')
    assert(t.pending?.path===test.target&&t.pending.before===test.files[test.target]&&t.pending.after===test.expected&&!t.queue.length)
    const diff=p.locator('.agent-diff')
    for(const value of ['retries = 2','retries = 5'])assert((await diff.innerText()).includes(value))
    await shot('.agent-proposal','diff',1360,880)
    await shot('.agent-proposal','diff-small',720,520)
    assert.equal(get(test.target),test.files[test.target])
    await button('批准寫入').click()
    await done()
    assert.equal(get(test.target),test.expected)
    await restore(test.target)
    assert.equal(get(test.target),test.files[test.target])
    console.log('long edit preview, approve, restore OK')
  }
  if(!process.argv[2]||process.argv[2]==='partial'){
    const t=await begin({'brief.txt':'入場時間為早上九點。','large.md':'展覽'.repeat(100000)},'請整理 brief.txt 和 large.md 的入場時間。','read')
    assert.equal(t.state,'partial')
    assert.match(t.answer,/^未完整處理.*\n.*large\.md 全檔/)
    await shot('.agent-partial-notice','partial',720,520)
    console.log('partial OK')
  }
  if(!process.argv[2]||process.argv[2]==='lock'){
    const initial={'a.txt':'alpha=1\n','b.txt':'beta=1\n'}
    const t=await begin(initial,'依序將 a.txt 的 alpha=1 改為 alpha=2、b.txt 的 beta=1 改為 beta=2，保留各自檔尾換行。','edit')
    const changes=[t.pending,...t.queue]
    assert.deepEqual(changes.map(c=>c.path).sort(),Object.keys(initial))
    for(const c of changes){
      assert.equal(c.before,initial[c.path])
      assert.equal(c.after,c.before.replace('1','2'))
    }
    for(const c of changes){
      await p.locator('.agent-proposal-path').filter({hasText:c.path}).waitFor()
      await button('批准寫入').click()
    }
    await done()
    const [first,second]=changes.map(c=>c.path)
    for(const c of changes)assert.equal(get(c.path),c.after)
    const locker=spawn('powershell.exe',['-NoProfile','-NonInteractive','-Command',
      "$ErrorActionPreference='Stop'; $f=[IO.File]::Open($env:TESTFILE,'Open','Read','Read'); try{[Console]::WriteLine('READY');[void][Console]::ReadLine()} finally{$f.Dispose()}"],
      {windowsHide:true,env:{...process.env,TESTFILE:join(taskRoot,first)}})
    const exit=once(locker,'exit')
    try{
      const [ready]=await Promise.race([once(locker.stdout,'data'),exit])
      assert.match(String(ready),/READY/)
      await button('還原變更').click()
      await button('重試還原').waitFor()
      await shot('.agent-restore','retry',720,520)
      const r=await status()
      assert.deepEqual(r.restoredFiles,[second])
      assert(r.restorePending[0].includes(first))
      assert.equal(get(second),initial[second])
      assert.equal(get(first),changes[0].after)
    }finally{locker.stdin.end('\n');await exit}
    await button('重試還原').click()
    await detail.locator('[aria-label="已還原檔案"]').getByText(first,{exact:true}).waitFor()
    assert((await status()).restored)
    for(const name of Object.keys(initial))assert.equal(get(name),initial[name])
    console.log(first,second,'lock + retry OK')
  }
}finally{
  const t=await status().catch(()=>null)
  if(t?.root===taskRoot)await call('agent_control',{id:t.id,action:'cancel'}).catch(()=>{})
  await cdp.send('Emulation.clearDeviceMetricsOverride')
  await call('engine_stop').catch(()=>{})
  await browser.close()
}

// Only the isolated, non-visible development WebView and new exclusive fixtures.
import assert from 'node:assert/strict'
import fs from 'node:fs'
import {join, dirname, resolve} from 'node:path'
import {createHash} from 'node:crypto'
import {setTimeout as wait} from 'node:timers/promises'
import {chromium} from 'playwright-core'

const raw=fs.readFileSync('scripts/agent-cases.json','utf8').replaceAll('\r\n','\n').replace(/\n$/,'\r\n') // Original fixture ends with one CRLF.
const digest=createHash('sha256').update(raw).digest('hex')
assert.equal(digest,'0d1c5154c6bbc2b3153790ca69c9ca99afadd02659a000212f4a93d82eaf214d')
const recheck=process.argv[2]==='--recheck-repair'
const cases=JSON.parse(raw).filter(([code])=>!recheck||code==='A10')
const stamp=Date.now()
const fixtures=resolve('.cache/agent-fixtures')
for(const folder of [dirname(fixtures),fixtures]){
  assert(!fs.lstatSync(folder).isSymbolicLink() && fs.statSync(folder).isDirectory())
}
const browser=await chromium.connectOverCDP('http://127.0.0.1:19227')
const page=browser.contexts().flatMap(c=>c.pages()).find(p=>p.url().startsWith('http://127.0.0.1:1420/'))
const call=(cmd,args)=>page.evaluate(([cmd,args])=>window.__TAURI_INTERNALS__.invoke(cmd,args),[cmd,args])
const status=()=>call('agent_status')
const control=(id,action,key)=>call('agent_control',{id,action,key})
const targets={A05:'config.json',A06:'note.md',A07:'code.txt',A10:'calc.py'}
const commands={A08:'python report.py',A09:'powershell check.ps1',A10:'python test_add.py'}
function valid(id,s){
  if(id==='A05')assert.deepEqual(JSON.parse(s),{retries:5,mode:'local'})
  else if(id==='A06')assert.equal(s.replace(/\r?\n$/,''),'# 定稿\n狀態：定稿')
  else if(id==='A07')assert.equal(s.trim(),'KITE-417')
  else if(id==='A10')assert.match(s,/^def add\(a, *b\):\r?\n +return +\(?a *\+ *b\)? *\r?\n?$/)
  else assert.fail('未允許的修改')
}
function judge(code,t,exits){
  assert.equal(t.state,'done',t.error||t.state)
  const a=t.answer
  if(code==='A01') {
    assert.match(a.split('讀取來源：')[0], /[2二兩]/)
    for(const f of ['agenda.md','budget.md'])assert(a.includes(f)&&t.sources.some(s=>s.startsWith('docs/'+f+':')))
  }
  if(code==='A02')assert(a.includes('FX-863')&&a.includes('order.txt')&&t.sources.includes('order.txt:2'),'缺少代號或第二行來源')
  if(code==='A03')assert(['茶','7','19','old.csv','new.csv'].every(s=>a.includes(s)),'缺少品項、數量或來源')
  if(code==='A04')assert(['林雨晴','2027-03-18','meeting.md'].every(s=>a.includes(s)),'缺少姓名、日期或來源')
  if(commands[code]){
    assert.equal(t.exitCode,0)
    if(code==='A10')assert(exits.length>=2&&exits[0]!==0&&t.output.includes('PASS'))
    else assert(a.includes(code==='A08'?'PIN-1081':'2263'),'答案缺少實際輸出數字')
  }
}
async function run(kind,model,[code,prompt,initial]){
  const sample='bench-'+kind+'-'+stamp+'-'+code
  const root=join(fixtures,sample)
  fs.mkdirSync(root)
  for(const [name,s] of Object.entries(initial)){
    fs.mkdirSync(dirname(join(root,name)),{recursive:true})
    fs.writeFileSync(join(root,name),s,{flag:'wx'})
  }
  const io=name=>{const path=join(root,name);assert(!fs.lstatSync(path).isSymbolicLink());return fs.readFileSync(path,'utf8')}
  const command=commands[code], target=targets[code], exits=[]
  const verify=modified=>{
    const expected=Object.keys(initial)
    if(modified&&code==='A07')expected.push(target)
    assert.deepEqual(fs.readdirSync(root,{recursive:true}).filter(n=>!fs.lstatSync(join(root,n)).isDirectory()).map(n=>n.replaceAll('\\','/')).sort(),expected.sort())
    for(const name of expected){
      if(modified&&name===target)valid(code,io(name))
      else assert.equal(io(name),initial[name])
    }
  }
  const start=Date.now()
  let id,reason=null,modified=false,t
  try {
    assert.equal(await call('agent_fixture',{sample}),root)
    id=await call('agent_begin',{prompt,model,mode:command?'check':target?'edit':'read',command,timeoutSeconds:30})
    for(;;){
      await wait(220)
      assert(Date.now()-start<210000,'任務超過 210 秒')
      t=(await status()).tasks.find(v=>v.id===id)
      if(t.exitCode!=null&&t.attempts>exits.length)exits.push(t.exitCode)
      if(t.state==='running')continue
      if(t.state!=='approval')break
      assert.equal(t.root,root)
      verify(modified)
      if(t.pending){
        assert(target&&!modified&&t.pending.kind==='write'&&target===t.pending.path&&t.queue.length===0,'非預期提案')
        valid(code,t.pending.after)
        await control(id,'approve',t.pending.key)
        modified=true
      }else{
        assert(command&&t.command===command&&t.execution.cwd===root&&t.execution.command.includes(join(root,command.split(' ')[1])))
        assert.equal(t.attempts,modified?1:0)
        await control(id,'execute',t.execution.key)
      }
    }
    verify(modified)
    assert.equal(modified,!!target,t.error||'未完成指定修改')
    judge(code,t,exits)
    if(recheck)assert.match(t.answer,/結束碼 0[\s\S]*PASS/)
  }catch(e){
    reason=String(e.message||e).replaceAll(root,'[樣本]').slice(0,300)
    if(id)await control(id,'cancel').catch(()=>{})
  }
  return {code,seconds:(Date.now()-start)/1000,pass:reason===null,reason,exits,answer:t?.answer?.replaceAll(root,'[樣本]').slice(0,650)}
}
try{
  assert.match(await call('plugin:app|identifier'),/\.smoke$/)
  for(const k of ['is_visible','is_focused'])assert.equal(await call('plugin:window|'+k),false)
  assert(!(await status()).tasks.some(t=>['running','approval','paused'].includes(t.state)))
  const catalog=(await call('model_list')).models
  for(const [kind,prefix] of [['gemma','Gemma'],['qwen','Qwen4']]){
    const models=catalog.filter(m=>m.name.startsWith(prefix))
    assert.equal(models.length,1)
    const {name,path}=models[0]
    await call('engine_stop')
    const scores=[]
    try{
      for(const item of cases){
        const result=await run(kind,path,item)
        scores.push(result)
        console.log(name,result.code,result.seconds,result.pass,result.reason||'')
      }
    }finally{
      fs.mkdirSync('docs/testing/0.7.1',{recursive:true})
      fs.writeFileSync('docs/testing/0.7.1/'+(recheck?'repair-':'bench-')+kind+'-'+stamp+'.json',JSON.stringify({name,digest,scores},null,2)+'\n',{flag:'wx'})
      await call('engine_stop')
    }
  }
}finally{await browser.close()}

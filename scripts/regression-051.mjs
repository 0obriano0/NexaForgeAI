// Read review samples only. No tests run in the original directory.
import {chromium} from 'playwright-core'
import assert from 'node:assert/strict'
import {setTimeout as wait} from 'node:timers/promises'
import fs from 'node:fs'
import {join,resolve} from 'node:path'
import {createHash} from 'node:crypto'
const tag=process.argv[2]
assert(/^(before|after)(-\d+)?$/.test(tag))
const dir=resolve('.cache/agent-fixtures')
for(const p of [resolve('.cache'),dir])assert(!fs.lstatSync(p).isSymbolicLink()&&fs.statSync(p).isDirectory())
const browser=await chromium.connectOverCDP('http://127.0.0.1:19227')
const p=browser.contexts().flatMap(c=>c.pages()).find(p=>p.url().startsWith('http://127.0.0.1:1420/'))
const call=(cmd,args)=>p.evaluate(([cmd,args])=>window.__TAURI_INTERNALS__.invoke(cmd,args),[cmd,args])
const tests=[
 ['meeting.md','整理 meeting.md 裡所有的待辦事項，列出負責人和期限。'],
 ['app.toml','把 app.toml 中 network 的 retries 改成 5，其他保留。']]
const results=[]
try{
 assert.match(await call('plugin:app|identifier'),/\.smoke$/)
 for(const k of ['is_visible','is_focused'])assert.equal(await call('plugin:window|'+k),false)
 const model=(await call('model_list')).models.find(m=>m.name.startsWith('Gemma')).path
 for(const [i,[name,prompt]] of tests.entries()){
  const sample='bench-gemma-'+Date.now()+'-A0'+(i+1),root=join(dir,sample)
  fs.mkdirSync(root)
  const source=fs.readFileSync(join('claude/reviews/v050-evidence',name),'utf8')
  const path=join(root,name)
  fs.writeFileSync(path,source,{flag:'wx'})
  assert.equal(await call('agent_fixture',{sample}),root)
  const id=await call('agent_begin',{prompt,model,mode:i?'edit':'read'})
  const control=(action,key)=>call('agent_control',{id,action,key})
  const started=Date.now()
  let t,applied=false
  try{
   for(;;){
    await wait(250)
    t=(await call('agent_status')).tasks.find(t=>t.id===id)
    if(Date.now()-started>150000)throw Error('timeout')
    if(t.state==='running')continue
    if(i===1&&t.state==='approval'&&t.pending?.path===name&&t.pending.before===source&&t.pending.after===source.replace('retries = 2','retries = 5')&&!t.queue.length&&!applied){
      await control('approve',t.pending.key)
      applied=true
      continue
    }
    break
   }
   const pass=t.state==='done'&&(i?applied&&fs.readFileSync(path,'utf8')===source.replace('retries = 2','retries = 5'):
    ['林雨晴','陳柏宇','黃詩涵','周子昂'].every(n=>t.answer.includes(n))&&[5,9,14,18].every(d=>new RegExp('3\\s*(?:月|/|-)\\s*0?'+d+'(?!\\d)').test(t.answer)))
   results.push({name,sha256:createHash('sha256').update(source).digest('hex'),state:t.state,error:t.error,answer:t.answer,sources:t.sources,read:t.steps.filter(v=>v.includes('已讀')),pass})
   if(applied){await control('undo');assert.equal(fs.readFileSync(path,'utf8'),source)}
  }finally{await control('cancel').catch(()=>{})}
 }
 console.log(results)
 fs.mkdirSync('docs/testing/0.6.0',{recursive:true})
 fs.writeFileSync('docs/testing/0.6.0/'+tag+'-'+Date.now()+'.json',JSON.stringify(results,null,2)+'\n',{flag:'wx'})
 assert(results.every(t=>t.pass))
}finally{await call('engine_stop').catch(()=>{});await browser.close()}

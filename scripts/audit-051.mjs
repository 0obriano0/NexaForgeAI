import fs from 'node:fs'
import {chromium} from 'playwright-core'
import cases from './agent-medium-cases.mjs'
import assert from 'node:assert/strict'
const browser=await chromium.connectOverCDP('http://127.0.0.1:19227')
const page=browser.contexts().flatMap(c=>c.pages()).find(p=>p.url().startsWith('http://127.0.0.1:1420/'))
const call=cmd=>page.evaluate(cmd=>window.__TAURI_INTERNALS__.invoke(cmd),cmd)
try {
  assert.equal(await call('plugin:window|is_visible'),false)
  assert.match(await call('plugin:app|identifier'),/\.smoke$/)
  const {tasks}=await call('agent_status')
  const dir='docs/testing/0.6.0/'
  const reports=fs.readdirSync(dir).filter(n=>/^medium-.*\.json$/.test(n)).sort()
  const records=[]
  for(const report of reports) {
    const {scores}=JSON.parse(fs.readFileSync(dir+report))
    for(const s of scores){
      const test=cases.find(c=>c.id===s.id)
      const task=tasks.find(t=>t.id===s.taskId)
      assert(task&&task.root.endsWith(s.sample))
      const proof=task.steps.filter(v=>v.startsWith('已分析 ')||v.startsWith('已讀 ')||v.startsWith('已掃描完整'))
      let fileCount=0,bytes=0
      for(const [name,text] of Object.entries(test.files)){
        bytes+=Buffer.byteLength(text)
        fileCount++
        assert(proof.some(v=>v.startsWith('已讀 '+name+':1–')&&v.endsWith('共 '+Buffer.byteLength(text)+' 位元組）')))
        if(test.target)continue
        const ranges=proof.filter(v=>v.startsWith('已分析 ')).flatMap(v=>[...v.matchAll(/([^ 、]+) 第 (\d+)–(\d+) 行（位元組 (\d+)–(\d+)）/g)]).filter(m=>m[1]===name)
        let offset=0
        for(const [,file,a,b,x,y] of ranges){
          assert.equal(+x,offset+1)
          assert(+y>=+x)
          offset=+y
        }
        assert.equal(offset,Buffer.byteLength(text))
      }
      assert.equal(bytes,s.inputBytes)
      records.push({report,id:s.id,task:s.taskId,fileCount,bytes,proof})
    }
  }
  console.log('verified',records.length,'task records')
  fs.writeFileSync(dir+'coverage-'+Date.now()+'.json',JSON.stringify(records,null,2)+'\n',{flag:'wx'})
}finally{await browser.close()}

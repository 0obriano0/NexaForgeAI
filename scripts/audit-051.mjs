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
  const dir='docs/testing/0.7.1/'
  const since=process.argv[2]
  if(since!==undefined)assert(/^\d{13}$/.test(since),'須提供驗收開始時間（毫秒）')
  const reports=fs.readdirSync(dir).filter(name=>{
    const match=/^medium-(?:gemma|qwen)-(\d+)\.json$/.exec(name)
    return match&&(!since||Number(match[1])>=Number(since))
  }).sort()
  assert(reports.length,'找不到本次六題報告')
  const records=[]
  for(const report of reports) {
    const {scores}=JSON.parse(fs.readFileSync(dir+report))
    for(const s of scores){
      const test=cases.find(c=>c.id===s.id)
      const task=tasks.find(t=>t.id===s.taskId)
      assert(task&&task.root.endsWith(s.sample))
      const proof=task.steps.filter(v=>v.startsWith('已分析 ')||v.startsWith('已讀 ')||v.startsWith('已掃描完整'))
      // v0.6 added a native CSV comparator. It processes the full tables
      // directly, so it must not claim to have made any LLM chunk calls.
      const csv=Object.keys(test.files).every(n=>n.endsWith('.csv')) && task.answer.startsWith('依第一欄的唯一識別值比對')
      if(csv){
        assert.equal(task.state,'done')
        assert.equal(task.answer,s.answer)
        assert.equal(s.pass,true)
        const [left,right]=Object.values(test.files).map(text=>text.trimEnd().split(/\r?\n/).map(line=>line.split(',')))
        assert.equal(left.length,right.length)
        const diff=[]
        for(let i=0;i<left.length;i++){
          assert.equal(left[i][0],right[i][0])
          if(left[i][1]!==right[i][1])diff.push(`- 異動 ${left[i][0]} | ${left[i][1]} → ${right[i][1]}（before.csv:${i+1}、after.csv:${i+1}）`)
        }
        assert.deepEqual(task.answer.split('\n').filter(line=>line.startsWith('- ')),diff)
        assert(task.answer.includes(`新增 0／刪除 0／異動 ${diff.length}\n`))
      }
      let fileCount=0,bytes=0
      for(const [name,text] of Object.entries(test.files)){
        bytes+=Buffer.byteLength(text)
        fileCount++
        assert(proof.some(v=>v.startsWith('已讀 '+name+':1–')&&v.endsWith('共 '+Buffer.byteLength(text)+' 位元組）')))
        if(csv){
          const range=name+':1–'+text.trimEnd().split(/\r?\n/).length
          assert(task.answer.includes(range+'、'))
          assert(proof.includes('已讀 '+range+'（完整文字，共 '+Buffer.byteLength(text)+' 位元組）'))
          continue
        }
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
      records.push({report,id:s.id,task:s.taskId,fileCount,bytes,method:csv?"native_csv":test.target?"local_patch":"segments",proof})
    }
  }
  console.log('verified',records.length,'task records')
  fs.writeFileSync(dir+'coverage-'+Date.now()+'.json',JSON.stringify(records,null,2)+'\n',{flag:'wx'})
}finally{await browser.close()}

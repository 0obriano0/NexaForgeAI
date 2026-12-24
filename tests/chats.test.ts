import {describe,expect,it} from 'vitest'
import {inherited, initial, budget, type TreeNode} from '../src/chats'

describe('對話繼承與分載',()=>{
  const tree:TreeNode[]=Array.from({length:200},(_,i)=>({
    id:i+1, parent:i||null, title:String(i+1), kind:i===0?'project':'chat',
    model:i===0?'model':null,prompt:i===37?'prompt':null, thinking:false
  }))
  it('任意深度各自尋找最近的設定',()=>{
    expect(inherited(tree,200,'model','default')).toEqual({value:'model',source:'1'})
    expect(inherited(tree,200,'prompt','default')).toEqual({value:'prompt',source:'38'})
    expect(inherited(tree,36,'prompt','default').value).toBe('default')
    expect(inherited(tree,null,'model','default').value).toBe('default')
  })
  it('顯示卡層數、上下文與 RAM 預估一致',()=>{
    const moe={sizeBytes:18556686752,layers:48}
    const full=budget(moe,initial)
    const split=budget(moe,{...initial,hybrid:true})
    expect(full.layers).toBeNull()
    expect(split.layers).toBe(14)
    expect(split.vram).toBeLessThan(full.vram)
    expect(split.ram).toBeGreaterThan(full.ram)
    expect(split.text).toMatch(/預估.*較慢/)
    expect(budget(moe,{...initial,context:16384}).vram).toBeGreaterThan(full.vram)
    expect(budget({...moe,layers:null},{...initial,hybrid:true}).layers).toBeNull()
  })
})

describe('MoE 專家分載',()=>{
  const model={sizeBytes:18556686752,layers:48,moe:true}
  it('預設只將專家移至 CPU，隨可用顯示記憶體改變，保留安全空間',()=>{
    const a=budget(model,initial,10),b=budget(model,initial,8)
    expect(a.automatic).toBe(true)
    expect(a.layers).toBeNull()
    expect(a.cpuMoe).toBeLessThan(b.cpuMoe!)
    expect(a.vram+1.5).toBeLessThanOrEqual(10)
    expect(b.required).toBeLessThanOrEqual(8)
    expect(b.ram).toBeGreaterThan(a.ram)
    expect(budget(model,initial,24).cpuMoe).toBeNull()
    expect(budget(model,initial,2).required).toBeGreaterThan(2)
  })
  it('手動選擇專家比例、整層和一般模型互不混淆',()=>{
    const settings={...initial,moeMode:'manual' as const,cpuPercent:81}
    expect(budget(model,settings,10).cpuMoe).toBe(39)
    expect(budget(model,{...settings,moeMode:'layers'},10).layers).toBe(14)
    const dense={sizeBytes:5027783488,layers:36,moe:false}
    expect(budget(dense,settings,10)).toEqual(budget(dense,initial,10))
    expect(budget(dense,{...settings,hybrid:true},10).layers).toBe(10)
  })
})

it('分片容量加總後只扣除可按需讀取的查表資料，按實際專家大小估算',()=>{
  const m={sizeBytes:32897838496,expertBytes:18119393280,lazyBytes:11520258048,layers:40,moe:true}
  const p=budget(m,{...initial,context:4096},9.61)
  expect(p.cpuMoe).toBe(32)
  expect(p.ram).toBeCloseTo(18.83,1)
  expect(p.required).toBeLessThan(9.61)
  expect(p.text).toContain('4 GiB RAM')
  expect(budget({...m,lazyBytes:0},initial,9.61).required).toBeGreaterThan(9.61)
})

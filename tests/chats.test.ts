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

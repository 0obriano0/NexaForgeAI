import { invoke } from '@tauri-apps/api/core'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import { useInference } from '../src/stores/inference'
import { useStudioStore } from '../src/stores/studio'
import type { Snapshot } from '../src/api'

vi.mock('@tauri-apps/api/core',()=>({invoke:vi.fn(), isTauri:()=>true}))
const invokeMock=vi.mocked(invoke)

describe('本機推理',()=>{
  beforeEach(()=>{
    setActivePinia(createPinia())
    invokeMock.mockReset()
  })
  it('無讀數、顯示記憶體不足或未驗證時不送啟動命令',async()=>{
    const ai=useInference()
    const studio=useStudioStore()
    ai.library={models:[{name:'test',path:'test.gguf',sizeBytes:42,estimatedGib:3,lazyBytes:0,expertBytes:0,parts:[{path:"test.gguf",sizeBytes:42,sha256:null}]}],warnings:[]}
    ai.selected='test.gguf'
    ai.engine={dir:'test',verified:true,bytes:42,problem:null}
    expect(ai.allowStart).toBe(false)
    studio.snapshot={vramFree:1} as Snapshot
    expect(ai.exceeds).toBe(true)
    await ai.start()
    expect(invokeMock).not.toHaveBeenCalled()
    studio.snapshot={vramFree:4} as Snapshot
    expect(ai.allowStart).toBe(true)
    ai.engine={...ai.engine,verified:false}
    expect(ai.allowStart).toBe(false)
  })
  it('停止時捨棄已送出但延遲傳回的回覆',async()=>{
    const ai=useInference()
    ai.status={state:'ready',pid:1,port:8080,gpu:'CUDA0',name:'test',error:null}
    ai.prompt='test'
    let finish!:(value:unknown)=>void
    invokeMock.mockImplementation(async command=>{
      if(command==='engine_ask')return new Promise(resolve=>{finish=resolve})
      if(command==='engine_status')return {state:'stopped',pid:null}
      return []
    })
    const ask=ai.ask()
    await ai.stop()
    finish({text:'outdated',tokensPerSecond:1})
    await ask
    expect(ai.reply).toBeUndefined()
    expect(ai.asking).toBe(false)
    expect(ai.ready).toBe(false)
  })
})

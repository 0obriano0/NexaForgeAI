import { computed, ref, shallowRef } from 'vue'
import { defineStore } from 'pinia'
import { invoke } from '@tauri-apps/api/core'
import {initial,budget} from '../chats'
import { chooseFolder } from '../api'
import { useStudioStore } from './studio'

type Model = {moe?:boolean,layers?:number|null,thinking?:boolean,name:string, path:string, sizeBytes:number, estimatedGib:number, lazyBytes:number, expertBytes:number, parts:{path:string,sizeBytes:number,sha256:string|null}[]}
type Engine = {dir:string, verified:boolean, bytes:number, problem:string|null}
type Status = {cpuMoe?:number|null,modelPath?:string|null,context?:number,gpuLayers?:number|null,state:'stopped'|'starting'|'ready'|'error', name:string|null, port:number|null, pid:number|null, gpu:string|null, error:string|null}
type Library = {models:Model[], warnings:string[]}
type Reply = {finish:string,text:string, tokensPerSecond:number}
const labels = {stopped:'引擎未啟動',starting:'載入中',ready:'運作中',error:'引擎異常'}

export const useInference = defineStore('inference',()=>{
  const studio=useStudioStore()
  const status=shallowRef<Status>()
  const engine=shallowRef<Engine>()
  const library=shallowRef<Library>({models:[],warnings:[]})
  const selected=ref('')
  const model=computed(()=>library.value.models.find(m=>m.path===selected.value))
  const free=computed(()=>studio.snapshot?.vramFree)
  const prefs=ref({...initial})
  const idleFree=ref<number|null>(null)
  const available=computed(()=>active.value?idleFree.value??free.value:free.value)
  const plan=computed(()=>budget(model.value,prefs.value,available.value))
  const exceeds=computed(()=>model.value!=null && free.value!=null && (plan.value.required>free.value || (prefs.value.hybrid&&!model.value.moe&&!plan.value.layers)))
  const logs=shallowRef<string[]>([])
  const imported=ref('')
  const error=ref('')
  const checking=ref(false)
  const launching=ref(false)
  const stopping=ref(false)
  const asking=ref(false)
  const pending=ref('')
  const prompt=ref('')
  const reply=shallowRef<Reply>()
  const ready=computed(()=>status.value?.state==='ready')
  const active=computed(()=>status.value?.pid!=null)
  const label=computed(()=>stopping.value?'停止中':launching.value?'載入中':status.value?labels[status.value.state]:'無法取得')
  const allowStart=computed(()=>!!(model.value && engine.value?.verified && free.value!=null && !exceeds.value && !checking.value && !stopping.value && !launching.value))
  let poll:ReturnType<typeof setInterval>|undefined
  let request=0
  let reading=false
  async function refresh(){
    const id=++request
    try {
      const s=await invoke<Status>('engine_status')
      if(id===request){
        if(!s.pid && free.value!=null)idleFree.value=free.value
        status.value=s
        if(s?.modelPath)selected.value=s.modelPath
      }
      if(s.pid || s.error || launching.value) await readLogs()
    } catch(e){if(id===request){status.value=undefined;error.value=String(e)}}
  }
  async function readLogs(){logs.value=await invoke<string[]>('engine_logs')}
  function monitor(){
    if(poll)return
    void refresh()
    poll=setInterval(async()=>{
      if(reading)return
      reading=true
      try{await refresh()}finally{reading=false}
    },1500)
  }
  function dispose(){clearInterval(poll);poll=undefined}
  async function scan(preferred?:string){
    const list=await invoke<Library>('model_list')
    library.value=list
    if(preferred)selected.value=preferred
    if(!model.value)selected.value=list.models[0]?.path??''
  }
  async function prepare(force=false){
    if(checking.value)return
    checking.value=true
    try {
      await Promise.all([scan(),readLogs(),refresh()])
      if(force||!engine.value)engine.value=await invoke<Engine>('engine_info')
      if(force)error.value=''
    } catch(e){error.value=String(e)}
    finally{checking.value=false}
  }
  async function pick(){
    checking.value=true
    imported.value=''
    try {
      const file=await invoke<Model|null>('pick_gguf')
      if(file){await scan(file.path);error.value='';reply.value=undefined;imported.value='已選取 '+file.name+'，原檔留在原位置。'}
    } catch(e){error.value=String(e);await readLogs()}
    finally{checking.value=false}
  }
  async function importEngine(){
    imported.value=''
    const dir=await chooseFolder(engine.value?.dir??'').catch(e=>{error.value=String(e);return null})
    if(dir)pending.value=dir
  }
  async function confirmImport(){
    checking.value=true
    try {
      engine.value=await invoke<Engine>('engine_import',{dir:pending.value})
      pending.value=''
      imported.value='已驗證並記住引擎位置。'
      error.value=''
    } catch(e){error.value=String(e)}
    finally{checking.value=false;await readLogs()}
  }
  let action=0
  async function start(restart=false){
    if(!allowStart.value&&!restart)return
    if(launching.value||stopping.value||!model.value)return
    imported.value=''
    const id=++action
    launching.value=true
    error.value=''
    reply.value=undefined
    try{await invoke('engine_start',{path:selected.value,restart,context:prefs.value.context,layers:plan.value.layers,cpuMoe:plan.value.cpuMoe,automatic:plan.value.automatic})}
    catch(e){if(id===action)error.value=String(e)}
    finally{
      if(id===action)launching.value=false
      await Promise.all([refresh(),readLogs(),studio.refresh()])
    }
  }
  async function stop(){
    ++action
    stopping.value=true
    launching.value=false
    error.value=''
    try{await invoke('engine_stop')}
    catch(e){error.value=String(e)}
    finally{stopping.value=false;await Promise.all([refresh(),readLogs(),studio.refresh()])}
  }
  async function ask(){
    if(!ready.value||!prompt.value.trim()||asking.value)return
    const id=action
    asking.value=true
    reply.value=undefined
    error.value=''
    try{
      const answer=await invoke<Reply>('engine_ask',{prompt:prompt.value.trim(),system:prefs.value.prompt,limit:prefs.value.limit})
      if(id===action)reply.value=answer
    }catch(e){if(id===action)error.value=String(e)}
    finally{asking.value=false;await refresh()}
  }
  return {prefs,plan,available,scan,refresh,imported,status,engine,library,selected,model,free,exceeds,logs,error,checking,launching,stopping,asking,
    pending,prompt,reply,ready,active,label,allowStart,monitor,dispose,prepare,pick,importEngine,confirmImport,start,stop,ask}
})

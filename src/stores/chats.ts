import {computed,ref,watch} from 'vue'
import {defineStore} from 'pinia'
import {useRouter} from 'vue-router'
import {Channel,invoke} from '@tauri-apps/api/core'
import {useInference} from './inference'
import {useStudioStore} from './studio'
import {type TreeNode,type Message,type Prefs,initial,budget,inherited} from '../chats'

type Update={phase?:string,begin?:number,delta?:string,reasoning?:boolean}
export const useChats=defineStore('chats',()=>{
  const ai=useInference(),studio=useStudioStore(),router=useRouter()
  const nodes=ref<TreeNode[]>([]), messages=ref<Message[]>([])
  const prefs=ref<Prefs>({...initial})
  watch(prefs,v=>{ai.prefs={...v}},{immediate:true})
  const currentId=ref<number|null>(null)
  const current=computed(()=>nodes.value.find(n=>n.id===currentId.value&&n.kind==='chat'))
  const busy=ref(false),loading=ref(false),phase=ref(''),error=ref(''),draft=ref('')
  const modal=ref<'node'|'prefs'|'delete'|''>('')
  const form=ref<TreeNode>({id:0,title:'',parent:null,kind:'chat',prompt:null,model:null,thinking:false})
  const models=computed(()=>ai.library.models)
  const context=computed(()=>prefs.value.context),limit=computed(()=>prefs.value.limit)
  const fallback=computed(()=>prefs.value.model||models.value[0]?.path||'')
  const modelFor=(id?:number|null)=>inherited(nodes.value,id,'model',fallback.value).value
  const modelName=(path:string)=>models.value.find(m=>m.path===path)?.name || path.split(/[\\/]/).pop() || '未選擇模型'
  const effectiveModel=computed(()=>modelFor(currentId.value))
  const inheritedModel=computed(()=>modelFor(current.value?.parent))
  const prompt=computed(()=>inherited(nodes.value,currentId.value,'prompt',prefs.value.prompt))
  const effectivePrompt=computed(()=>prompt.value.value)
  const promptSource=computed(()=>prompt.value.source)
  const selected=computed(()=>models.value.find(m=>m.path===effectiveModel.value))
  const supportsThinking=computed(()=>!!selected.value?.thinking)
  const plan=computed(()=>budget(selected.value,prefs.value,ai.available))
  const estimate=computed(()=>{
    const pending=ai.active && ai.status?.modelPath!==effectiveModel.value && selected.value && !busy.value
    return (pending?'送出時切換模型 · ':'')+plan.value.text
  })
  const blocked=computed(()=>{
    if(restoring.value)return '正在還原對話…'
    if(loading.value||editing.value)return '正在更新對話…'
    if(!selected.value)return '無法取得模型。請在「已安裝模型」匯入或選擇可用的 GGUF。'
    if(!selected.value.moe&&prefs.value.hybrid&&!plan.value.layers)return '無法判斷模型層數，請改用全 GPU。'
    const free=ai.active?studio.snapshot?.vramTotal:studio.snapshot?.vramFree
    if(plan.value.expert && free==null)return '無法取得可用顯示記憶體。'
    if(plan.value.expert && free!=null&&plan.value.required>free)return '顯示記憶體不足，請增加交由 CPU 的專家比例或改用整層分載。'
    if(free!=null&&plan.value.required>free)return '顯示記憶體不足，請在對話設定啟用混合載入或減少 GPU 層數。'
    if(ai.asking||ai.launching||ai.stopping)return '請等待引擎工作完成。'
    return ''
  })
  const backups=ref<string[]>([]),backupWarning=ref(''),restoring=ref(false)
  async function listBackups(){
    try{
      const result=await invoke<{files:string[],warning:string|null}>('backup_list')
      backups.value=result.files
      backupWarning.value=result.warning||''
    } catch(e){backupWarning.value=String(e)}
  }
  async function restore(name:string){
    if(busy.value||restoring.value||editing.value||loading.value)throw Error('請先等目前工作完成。')
    restoring.value=true
    try{
      const previous=await invoke<string>('backup_restore',{name,confirmed:true})
      currentId.value=null;messages.value=[];draft.value='';drafts.clear();folded.value.clear()
      nodes.value=[];error.value='';prefs.value={...initial}
      await init()
      return previous
    }finally{restoring.value=false;await listBackups()}
  }
  const folded=ref(new Set<number>())
  const drafts=new Map<number,string>()
  const editing=ref(false)
  async function reload(){nodes.value=await invoke<TreeNode[]>('chat_nodes')}
  async function init(){
    await listBackups()
    try{
      await reload()
      prefs.value=await invoke<Prefs|null>('chat_preferences',{update:null})||{...initial}
      await ai.scan()
    }catch(e){error.value=String(e)}
  }
  watch(()=>studio.settings?.modelDir,()=>{void ai.scan().catch(e=>{error.value=String(e)})})
  async function open(id:number){
    if(busy.value||loading.value||restoring.value)return
    loading.value=true
    try{
      const history=await invoke<Message[]>('chat_messages',{id})
      if(currentId.value!==id){
        if(currentId.value)drafts.set(currentId.value,draft.value)
        draft.value=drafts.get(id)||''
      }
      currentId.value=id
      messages.value=history
      error.value=''
      let parent=current.value?.parent
      while(parent){folded.value.delete(parent);parent=nodes.value.find(n=>n.id===parent)?.parent}
      await router.push('/chat')
    }catch(e){error.value=String(e)}finally{loading.value=false}
  }
  function edit(id:number){
    const n=nodes.value.find(n=>n.id===id)
    if(!n||busy.value)return
    error.value='';form.value={...n};modal.value='node'
  }
  function create(kind:TreeNode['kind'],parent:number|null){
    if(busy.value)return
    error.value=''
    form.value={kind,id:0,title:'',parent,model:null,prompt:null,thinking:false}
    modal.value='node'
  }
  const newChat=(parent:number|null)=>create('chat',parent)
  async function chatWithModel(path:string){
    if(busy.value||editing.value||loading.value||restoring.value)throw Error('請先等目前的對話工作完成。')
    await ai.scan()
    const pathKey=(value:string)=>value.replaceAll('/','\\').toLowerCase()
    const target=pathKey(path)
    const found=models.value.find(m=>pathKey(m.path)===target)
    if(!found)throw Error('重新掃描後找不到此模型，請確認模型檔案仍可存取。')
    if(busy.value||editing.value||loading.value||restoring.value)throw Error('請先等目前的對話工作完成。')
    await persist({id:0,kind:'chat',parent:null,title:found.name||'新對話',model:found.path,prompt:null,thinking:false})
    if(error.value)throw Error(error.value)
  }
  function preferences(){if(!busy.value){error.value='';modal.value='prefs'}}
  async function persist(node:TreeNode,show=true){
    if(busy.value||editing.value||restoring.value)return
    editing.value=true
    try {
      const id=await invoke<number>('chat_put',{node})
      await reload()
      error.value='';modal.value=''
      if(node.parent)folded.value.delete(node.parent)
      if(show&&node.kind==='chat')await open(id)
    }catch(e){error.value=String(e)}finally{editing.value=false}
  }
  async function remove(){
    if(modal.value!=='delete'||busy.value||editing.value)return
    editing.value=true
    try{
      const id=form.value.id
      await invoke('chat_remove',{id,confirmed:true})
      if(id===currentId.value){currentId.value=null;draft.value='';messages.value=[];await router.push('/')}
      drafts.delete(id);await reload();modal.value='';error.value=''
    }catch(e){error.value=String(e)}finally{editing.value=false}
  }
  async function savePrefs(update:Prefs){
    try{prefs.value=await invoke<Prefs>('chat_preferences',{update});modal.value='';error.value=''}
    catch(e){error.value=String(e)}
  }
  const setModel=(path:string)=>current.value&&persist({...current.value,model:path||null},false)
  const setThinking=(enabled:boolean)=>current.value&&persist({...current.value,thinking:enabled},false)
  async function cancel(){
    if(!busy.value)return
    phase.value='正在停止…'
    try{await invoke('chat_cancel')}catch(e){error.value=String(e)}
  }
  async function send(continuation=false){
    const id=currentId.value
    if(!id||blocked.value||busy.value||editing.value||(!continuation&&!draft.value.trim()))return
    busy.value=true;error.value='';phase.value='正在準備對話…'
    const question=continuation?null:draft.value
    const events=new Channel<Update>()
    events.onmessage=u=>{
      if(!busy.value||id!==currentId.value)return
      if(u.phase)phase.value=u.phase
      if(u.begin){
        if(question!==null){
          if(draft.value===question)draft.value=''
          messages.value.push({id:-u.begin,role:'user',content:question,reasoning:'',finish:'stop',error:null},
            {id:u.begin,role:'assistant',content:'',reasoning:'',finish:'streaming',error:null})
        }else{const last=messages.value.at(-1);if(last)last.finish='streaming'}
      }
      if(u.delta){
        const last=messages.value.at(-1)
        if(last)last[u.reasoning?'reasoning':'content']+=u.delta
        phase.value=u.reasoning?'思考中':'正在生成回覆…'
      }
    }
    try{
      await invoke('chat_send',{turn:{id,question,path:effectiveModel.value,system:effectivePrompt.value,context:context.value,
        limit:limit.value,layers:plan.value.layers,cpuMoe:plan.value.cpuMoe,automatic:plan.value.automatic,
        thinking:supportsThinking.value&&!!current.value?.thinking},events})
    }catch(e){error.value=String(e)}
    finally{
      events.onmessage=()=>{}
      try{
        messages.value=await invoke<Message[]>('chat_messages',{id})
        if(messages.value.at(-1)?.error===error.value)error.value=''
      }catch(e){error.value=String(e)}
      busy.value=false;phase.value=''
      void ai.refresh();void studio.refresh()
    }
  }
  return {backups,backupWarning,restoring,restore,listBackups,nodes,messages,prefs,currentId,current,busy,loading,phase,error,draft,modal,form,editing,models,context,limit,
    modelFor,modelName,effectiveModel,inheritedModel,effectivePrompt,promptSource,supportsThinking,estimate,blocked,folded,
    init,reload,open,edit,create,newChat,chatWithModel,preferences,persist,remove,savePrefs,setModel,setThinking,cancel,send}
})

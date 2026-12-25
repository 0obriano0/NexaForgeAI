export type TreeNode={id:number, parent:number|null, title:string, kind:'project'|'chat', model:string|null, prompt:string|null, thinking:boolean}
export type KnowledgeSource={path:string,line:number,text:string}
export type Message={id:number, role:string,content:string,reasoning:string,finish:string,error:string|null,sources?:KnowledgeSource[]}
export type Prefs={model:string,prompt:string,context:number,limit:number,hybrid:boolean,percent:number,moeMode:'auto'|'manual'|'layers',cpuPercent:number}
export const builtIn="For EACH turn, choose the language again using ONLY the latest user message. An explicit language request applies to that turn only unless the user says otherwise. Reply only in the chosen language. Never add other language versions. 繁體與簡體中文視為不同語言。若本輪問題是繁體中文，請只用台灣繁體中文回答，除非本輪另有指定。保留程式碼、專有名詞及引用原文。"
export const initial:Prefs={model:'',prompt:builtIn,context:8192,limit:2048,hybrid:false,percent:30,moeMode:'auto',cpuPercent:80}
export function inherited(nodes:TreeNode[],start:number|null|undefined,field:'model'|'prompt',fallback:string){
  const index=new Map(nodes.map(n=>[n.id,n]))
  let id=start
  for(let i=0;i<index.size && id!=null;i++){
    const node=index.get(id)
    if(!node)break
    const value=node[field]
    if(value)return {source:node.title,value}
    id=node.parent
  }
  return {source:'全域預設',value:fallback}
}
export type WeightInfo={sizeBytes:number,lazyBytes?:number,expertBytes?:number,layers?:number|null,moe?:boolean}
export const reserve=1.5
// Same memory model as engines/mod.rs. Leave non-expert tensors and KV on GPU.
export function budget(m:WeightInfo|undefined,p:Prefs,free?:number|null){
  const total=m?.layers||0
  const expert=!!m?.moe && total>1 && p.moeMode!=='layers'
  const automatic=expert && p.moeMode==='auto'
  const lazy=(m?.lazyBytes||0)/1073741824
  const size=(m?.sizeBytes||0)/1073741824-lazy
  const experts=m?.expertBytes?m.expertBytes/1073741824:size*.91
  const expertHost=(n:number)=>experts*n/Math.max(1,total)
  const expertVram=(n:number)=>(size-expertHost(n))*1.02+.85+p.context/8192*.60
  let recommended=0
  if(m?.moe && free!=null){
    while(recommended<total && expertVram(recommended)+reserve>free)recommended++
  }
  const cpu=expert?(automatic?recommended:Math.max(1,Math.round(total*p.cpuPercent/100))):0
  const cpuMoe=cpu||null
  const split=m?.moe?p.moeMode==='layers':p.hybrid
  const layers=split && total>1?Math.max(1,Math.floor(total*p.percent/100)):null
  const ratio=layers?layers/total:1
  const vram=expert?expertVram(cpu):size*ratio*1.05+1.25+p.context/8192*1.2
  // Additional host allocations were visible during expert generation.
  const ram=(expert?expertHost(cpu):size*(1-ratio))*1.08+1+(expert?Math.min(3.25,size*.2):0)
  const required=vram+(expert||lazy?reserve:0)
  let note=layers?' · GPU '+layers+'/'+total+' 層，混合載入會較慢':''
  if(expert)note=automatic&&free==null?' · 等待顯示記憶體讀數':
    ' · MoE '+(automatic?'自動':'手動')+(cpu?' · '+cpu+'/'+total+' 層專家交由 CPU，會較慢':' · 全 GPU')+' · 預留 '+reserve+' GiB'
  if(lazy)note+=' · '+lazy.toFixed(1)+' GiB 查表資料按需讀取，另預留 4 GiB RAM'
  const text=m?'預估 VRAM '+vram.toFixed(1)+' GiB · RAM '+ram.toFixed(1)+' GiB'+note:''
  return {layers,cpuMoe,automatic,expert,recommended,required,vram,ram,text}
}

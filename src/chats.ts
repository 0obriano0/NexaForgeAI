export type TreeNode={id:number, parent:number|null, title:string, kind:'project'|'chat', model:string|null, prompt:string|null, thinking:boolean}
export type Message={id:number, role:string,content:string,reasoning:string,finish:string,error:string|null}
export type Prefs={model:string,prompt:string,context:number,limit:number,hybrid:boolean,percent:number}
export const builtIn='Follow the language of the current user message unless the user explicitly requests a different language. Treat Traditional and Simplified Chinese as distinct. If asked in Traditional Chinese, reply in Traditional Chinese using natural Taiwanese vocabulary and conventions. 使用者以繁體中文提問時，以台灣繁體中文及台灣用語回答。使用者指定的回答語言優先。保留程式碼、專有名詞及引用原文，勿改寫為其他語言。'
export const initial:Prefs={model:'',prompt:builtIn,context:8192,limit:2048,hybrid:false,percent:30}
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
export function budget(m:{sizeBytes:number,layers?:number|null}|undefined,p:Prefs){
  const total=m?.layers||0
  const layers=p.hybrid && total>1?Math.max(1,Math.floor(total*p.percent/100)):null
  const ratio=layers?layers/total:1
  const size=(m?.sizeBytes||0)/1073741824
  const vram=size*ratio*1.05+1.25+p.context/8192*1.2
  const ram=size*(1-ratio)*1.08+1
  return {layers,vram,ram,text:m?'預估 VRAM '+vram.toFixed(1)+' GiB · RAM '+ram.toFixed(1)+' GiB'+(layers?' · GPU '+layers+'/'+total+' 層，混合載入會較慢':''):''}
}

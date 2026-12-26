<script setup lang="ts">
import {computed} from 'vue'
import {Folder,Plus,MessageSquare,Ellipsis,ChevronRight} from 'lucide-vue-next'
import {useChats} from '../stores/chats'
import {useTeam,stepStates,teamStates} from '../stores/team'
import type {TreeNode} from '../chats'
const c=useChats()
const teams=useTeam()
function subtitle(id:number){
  const entry=teams.byNode.get(id)
  if(entry?.step)return stepStates[entry.step.status]+' · '+(['text','bible','board'].includes(entry.step.kind)?c.modelName(entry.step.model):entry.step.model)
  if(entry)return teamStates[entry.team.status]+' · '+c.modelName(entry.team.model)
  return c.modelName(c.modelFor(id))
}
const props=defineProps<{project:boolean}>()
const rows=computed(()=>{
  const children=new Map<number|null,TreeNode[]>()
  for(const n of c.nodes){
    if(!children.has(n.parent))children.set(n.parent,[])
    children.get(n.parent)!.push(n)
  }
  const queue=(children.get(null)||[]).filter(n=>(n.kind==='project')===props.project).map(n=>({n,level:0}))
  const result=[]
  while(queue.length){
    const {n,level}=queue.pop()!
    const sub=children.get(n.id)||[]
    result.push({n,level,has:!!sub.length})
    if(c.folded.has(n.id))continue
    const entry=teams.byNode.get(n.id)
    if(entry&&!entry.step){
      const order=new Map(entry.team.steps.map((step,index)=>[step.id,index]))
      const work=sub.filter(child=>order.has(child.id)).sort((a,b)=>order.get(b.id)!-order.get(a.id)!)
      for(const child of [...sub.filter(child=>!order.has(child.id)),...work])queue.push({n:child,level:level+1})
    }else for(const child of sub)queue.push({n:child,level:level+1})
  }
  return result
})
function fold(id:number){if(!c.folded.delete(id))c.folded.add(id)}
</script>
<template>
  <div class="branch">
    <div class="tree-heading">{{ project?'專案':'單獨的對話' }}
      <button type="button" :aria-label="project?'新增專案':'新增對話'" :title="project?'新增專案':'新增對話'" :disabled="c.busy" @click="c.create(project?'project':'chat',null)"><Plus/></button>
    </div>
    <p v-if="!rows.length">{{ project?'還沒有專案':'還沒有對話' }}</p>
    <div v-for="{n,level,has} in rows" :key="n.id" class="tree-row" :class="{selected:c.currentId===n.id && $route.path==='/chat'}" :style="{paddingLeft:Math.min(level*10,40)+'px'}">
      <button v-if="has" class="fold" :aria-label="(c.folded.has(n.id)?'展開':'收合')+n.title" :aria-expanded="!c.folded.has(n.id)" @click="fold(n.id)"><ChevronRight/></button>
      <component v-else :is="n.kind==='project'?Folder:MessageSquare"/>
      <button class="tree-name" :aria-label="n.title" :disabled="c.busy" :title="n.title+' · '+subtitle(n.id)" :data-testid="teams.byNode.has(n.id) ? 'team-tree-node' : undefined" :data-node-id="n.id" @click="n.kind==='chat'?c.open(n.id):has?fold(n.id):c.edit(n.id)">
        <span>{{ level>4?'↳ '+level+' · ':'' }}{{ n.title }}</span><small>{{ subtitle(n.id) }}</small>
      </button>
      <button v-if="!teams.byNode.has(n.id)" :aria-label="'在「'+n.title+'」新增對話'" title="新增子對話" :disabled="c.busy" @click="c.newChat(n.id)"><Plus/></button>
      <button v-if="!teams.byNode.has(n.id)" :aria-label="'編輯「'+n.title+'」'" title="改名、移動、設定或刪除" :disabled="c.busy" @click="c.edit(n.id)"><Ellipsis/></button>
    </div>
  </div>
</template>

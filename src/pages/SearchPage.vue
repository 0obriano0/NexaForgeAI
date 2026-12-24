<script setup lang="ts">
import {ref,watch} from 'vue'
import {invoke} from '@tauri-apps/api/core'
import {useChats} from '../stores/chats'
const c=useChats(), q=ref(''), results=ref<number[]>([])
let seq=0
watch([q,()=>c.nodes],async()=>{
  const id=++seq
  try{const found=await invoke<number[]>('chat_search',{query:q.value.trim()});if(seq===id)results.value=found}
  catch(e){c.error=String(e)}
},{immediate:true})
</script>
<template>
  <h1>搜尋</h1>
  <div class="finder">
    <input type="search" v-model="q" placeholder="搜尋專案、對話名稱或訊息內容" aria-label="搜尋對話">
    <p v-if="!results.length">{{ q?'找不到相符的對話或專案。':'輸入關鍵字搜尋本機紀錄。' }}</p>
    <button v-for="n in c.nodes.filter(x=>results.includes(x.id))" :key="n.id" :disabled="c.busy" @click="n.kind==='chat'?c.open(n.id):c.edit(n.id)">
      {{ n.title }}<small>{{ n.kind==='chat'?'對話':'專案' }} · {{ c.modelName(c.modelFor(n.id)) }}</small>
    </button>
  </div>
</template>

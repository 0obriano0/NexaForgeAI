<script setup lang="ts">
import {computed,ref,watch} from 'vue'
import {History} from 'lucide-vue-next'
import {useChats} from '../stores/chats'
const c=useChats()
const selected=ref(''),feedback=ref(''),problem=ref('')
const dialog=ref<HTMLDialogElement>()
watch(()=>c.backups,names=>{
  if(!names.includes(selected.value))selected.value=names[0]||''
},{immediate:true})
function label(name:string){
  if(!name)return ''
  const date=new Date(Number(name.split('-')[2]?.slice(0,-6)))
  return date.toLocaleString('zh-TW',{hour12:false})+'.'+String(date.getMilliseconds()).padStart(3,'0')+' · '+(name.endsWith('daily.sqlite3')?'每日備份':'還原前備份')
}
const disabled=computed(()=>c.busy||c.restoring||!selected.value)
function confirm(){
  feedback.value='';problem.value=''
  dialog.value?.showModal()
}
async function restore(){
  if(disabled.value)return
  try{
    const previous=await c.restore(selected.value)
    feedback.value='已還原對話。原資料已存成 '+label(previous)
    selected.value=previous
  }catch(e){problem.value=String(e)}
  finally{dialog.value?.close()}
}
</script>
<template>
  <section class="panel section backups">
    <h2><History/>對話備份</h2>
    <p>每天第一次開啟時自動備份。每日備份保留最近 7 份，還原前備份另留 3 份，都包含思考內容。</p>
    <div class="row">
      <select v-model="selected" :disabled="!c.backups.length||c.restoring" aria-label="選擇對話備份">
        <option v-if="!c.backups.length" value="">尚無備份</option>
        <option v-for="name of c.backups" :key="name" :value="name">{{ label(name) }}</option>
      </select>
      <button class="button" :disabled="disabled" @click="confirm">還原對話</button>
    </div>
    <p v-if="feedback" role="status">{{ feedback }}</p>
    <p v-if="problem" role="alert">{{ problem }}</p>
    <dialog class="chat-dialog" ref="dialog" @cancel="c.restoring && $event.preventDefault()">
      <form @submit.prevent="restore">
        <h2>要還原這份備份嗎？</h2>
        <strong>{{ label(selected) }}</strong>
        <p>將取代所有專案、聊天、訊息、思考內容、模型指派、系統提示及對話偏好。未送出的草稿會清空。一般設定與模型檔案保持不變。</p>
        <p>先備份目前已儲存的對話資料，成功後才還原。還原前備份超過 3 份時會移除同類最舊的一份。每日備份不受影響。</p>
        <div class="dialog-actions">
          <button class="button" type="button" :disabled="c.restoring" @click="dialog?.close()">取消</button>
          <button class="button destructive" :disabled="disabled">{{ c.restoring?'正在備份與還原…':'備份並還原' }}</button>
        </div>
      </form>
    </dialog>
  </section>
</template>
<style scoped>
.backups p{margin-block:8px;line-height:1.6;overflow-wrap:anywhere}
.backups select{border:1px solid #414454;border-radius:8px;background:#13151d;color:#dddfea;min-width:0;padding:9px;flex:1}
.backups [role=alert]{color:#ffb1a6}
.backups [role=status]{color:var(--mint)}
</style>

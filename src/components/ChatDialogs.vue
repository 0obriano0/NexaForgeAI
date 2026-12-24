<script setup lang="ts">
import {computed,ref,watch,nextTick} from 'vue'
import {useRoute} from 'vue-router'
import {useInference} from '../stores/inference'
import {useChats} from '../stores/chats'
import {budget,builtIn} from '../chats'
const c=useChats()
const dialog=ref<HTMLDialogElement>()
const settings=ref({...c.prefs})
const kind=computed(()=>c.form.kind==='project'?'專案':'對話')
const route=useRoute(), ai=useInference()
const target=computed(()=>{
  if(route.path==='/models'||route.path==='/engines')return ai.model
  const selected=route.path==='/chat'&&c.current?c.effectiveModel:settings.value.model
  return c.models.find(m=>m.path===selected)||c.models[0]
})
const plan=computed(()=>budget(target.value,settings.value,ai.available))
watch(()=>c.modal,async value=>{
  if(!value){dialog.value?.close();return}
  if(value==='prefs')settings.value={...c.prefs}
  await nextTick()
  if(!dialog.value?.open)dialog.value?.showModal()
  if(value==='node')dialog.value?.querySelector('input')?.select()
})
function close(){c.modal='';c.error=''}
function save(){
  if(c.modal==='delete')return c.remove()
  if(c.modal==='prefs')return c.savePrefs(settings.value)
  return c.persist({...c.form,title:c.form.title.trim(),prompt:c.form.prompt?.trim()||null})
}
</script>
<template>
  <dialog class="chat-dialog" ref="dialog" @cancel.prevent="close">
    <form @submit.prevent="save">
      <template v-if="c.modal==='prefs'">
        <h2>對話設定</h2>
        <p>適用所有聊天與模型測試。調整上下文或分載後，下一次對話會重新載入模型。</p>
        <label>預設模型<select v-model="settings.model"><option value="">模型清單第一項</option><option v-for="m in c.models" :key="m.path" :value="m.path">{{ m.name }}</option></select></label>
        <div class="pref-grid">
          <label>上下文長度（Token）<input type="number" min="512" max="65536" required v-model.number="settings.context"></label>
          <label>回覆長度上限（Token）<input type="number" min="1" :max="Math.min(32768,settings.context-1)" required v-model.number="settings.limit"></label>
        </div>
        <template v-if="target?.moe">
          <label>MoE 分載方式
            <select aria-label="MoE 分載方式" v-model="settings.moeMode">
              <option value="auto">專家分載 · 自動建議</option>
              <option value="manual">專家分載 · 手動調整</option>
              <option value="layers">整層分載</option>
            </select>
          </label>
          <p v-if="plan.expert">將部分專家權重放在系統記憶體，GPU 仍參與推理。{{ ai.available==null?'無法取得顯示記憶體':'按可用約 '+ai.available.toFixed(1)+' GiB，建議將 '+plan.recommended+' 層的專家交由 CPU。啟動時會重新檢查。' }}</p>
          <label v-if="settings.moeMode==='manual'">交由 CPU 的專家層比例 {{ settings.cpuPercent }}%<input type="range" min="1" max="100" v-model.number="settings.cpuPercent"></label>
        </template>
        <label v-else class="mix"><input type="checkbox" v-model="settings.hybrid">混合載入至顯示卡和系統記憶體</label>
        <label v-if="target?.moe?settings.moeMode==='layers':settings.hybrid">GPU 層數比例 {{ settings.percent }}%<input type="range" min="1" max="95" step="1" v-model.number="settings.percent"></label>
        <p v-if="target?.moe||settings.hybrid">{{ target?.name }} · {{ plan.layers||plan.expert?plan.text:"無法判斷模型層數，無法混合載入。" }}</p>
        <label>預設系統提示<textarea rows="4" required v-model="settings.prompt"/></label>
        <button type="button" class="reset-text" @click="settings.prompt=builtIn">還原內建提示</button>
      </template>
      <template v-else-if="c.modal==='node'">
        <h2>{{ c.form.id?'編輯':'新增' }}{{ kind }}</h2>
        <label>{{ kind }}名稱<input required maxlength="120" v-model="c.form.title" :placeholder="'輸入'+kind+'名稱'"></label>
        <label>所屬專案或上層對話<select v-model="c.form.parent"><option :value="null">最上層</option>
          <option v-for="n in c.nodes.filter(x=>x.id!==c.form.id)" :key="n.id" :value="n.id">{{ n.kind==='project'?'專案':'對話' }} · {{ n.title }}</option>
        </select></label>
        <label>指定模型<select v-model="c.form.model"><option :value="null">沿用上層 · {{ c.modelName(c.modelFor(c.form.parent)) }}</option>
          <option v-for="m in c.models" :key="m.path" :value="m.path">{{ m.name }}</option></select></label>
        <label>系統提示<textarea rows="3" placeholder="留空沿用上層或全域預設" v-model="c.form.prompt"/></label>
      </template>
      <template v-else-if="c.modal==='delete'">
        <h2>確認刪除{{ kind }}？</h2>
        <p>「{{ c.form.title }}」將永久刪除，無法復原。其下的子項目會移到上一層。</p>
      </template>
      <p v-if="c.error" class="warning" role="alert">{{ c.error }}</p>
      <div class="dialog-actions">
        <button type="button" v-if="c.form.id&&c.modal==='node'" class="danger" @click="c.modal='delete'">刪除{{ kind }}</button>
        <button type="button" class="button" @click="close">取消</button>
        <button type="submit" class="button" :class="c.modal==='delete'?'destructive':'primary'" :disabled="c.editing">{{ c.modal==='delete'?'確認刪除':c.modal==='node'&&!c.form.id?'建立':'儲存' }}</button>
      </div>
    </form>
  </dialog>
</template>

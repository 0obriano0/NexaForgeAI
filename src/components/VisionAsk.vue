<script setup lang="ts">
import { ref, onUnmounted } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { ScanEye } from 'lucide-vue-next'
const dialog=ref<HTMLDialogElement>(), picker=ref<HTMLInputElement>()
const question=ref('請描述這張圖片。'), preview=ref(''), model=ref(''), answer=ref(''), issue=ref('')
const busy=ref(false)
let data:number[]=[]
function clear(){
  if(preview.value) URL.revokeObjectURL(preview.value)
  preview.value=''; data=[]; answer.value=''; issue.value=''
}
onUnmounted(clear)
async function open(){
  dialog.value?.showModal()
  if(busy.value)return
  busy.value=true
  try{
    model.value=await invoke<string|null>('vision_info')||''
    if(!model.value)issue.value='缺少 Gemma 4 12B 或相符的官方看圖元件。請到已安裝模型查看。'
  }catch(e){issue.value=String(e)}
  finally{busy.value=false}
}
async function choose(){
 const file=picker.value?.files?.[0]
 if(!file)return
 clear()
 busy.value=true
 try{
  if(!['image/png','image/jpeg','image/webp'].includes(file.type)||file.size>8388608)throw Error('請選 8 MiB 以內的 PNG、JPEG 或 WebP 圖片。')
  const src=await createImageBitmap(file)
  try {
   const canvas=document.createElement('canvas'), scale=Math.min(1,1280/Math.max(src.width,src.height))
   canvas.width=Math.max(1,Math.round(src.width*scale))
   canvas.height=Math.max(1,Math.round(src.height*scale))
   const ctx=canvas.getContext('2d')
   if(!ctx)throw Error('圖片無法解碼。')
   ctx.drawImage(src,0,0,canvas.width,canvas.height)
   const blob=await new Promise<Blob>((resolve,reject)=>canvas.toBlob(b=>b?resolve(b):reject(Error('轉換失敗。')),'image/png'))
   preview.value=URL.createObjectURL(blob)
   data=Array.from(new Uint8Array(await blob.arrayBuffer()))
  }finally{src.close()}
 }catch(e){issue.value=String(e)}
 finally{busy.value=false;if(picker.value)picker.value.value=''}
}
async function ask(){
 busy.value=true;issue.value='';answer.value=''
 try{answer.value=await invoke<string>('vision_ask',{model:model.value,image:data,question:question.value})}
 catch(e){issue.value=String(e)}
 finally{busy.value=false}
}
</script>
<template>
  <button class="button" type="button" data-testid="vision-open" @click="open"><ScanEye :size="16"/> 看圖</button>
  <Teleport to="body"><dialog ref="dialog" class="vision-modal" aria-label="本機看圖" @close="!busy && clear()">
    <div class="vision-body">
      <header><strong>本機看圖 · Gemma 4 12B</strong><button class="button" type="button" @click="dialog?.close()">關閉</button></header>
      <p>暫時釋放聊天模型。只回答這張圖的問題，不寫入聊天。圖片會在本機縮至長邊最多 1280 像素。</p>
      <input ref="picker" type="file" aria-label="選擇要詢問的圖片" accept="image/jpeg,image/png,image/webp" :disabled="busy||!model" @change="choose">
      <img v-if="preview" :src="preview" alt="選擇的圖片"/>
      <textarea v-model="question" rows="2" aria-label="看圖問題" :disabled="busy"></textarea>
      <button class="button primary" type="button" data-testid="vision-ask" :disabled="!model||!preview||busy||!question.trim()" @click="ask">{{busy?'本機處理中…':'詢問圖片內容'}}</button>
      <p v-if="issue" role="alert">{{issue}}</p>
      <div v-if="answer" data-testid="vision-answer">{{answer}}</div>
    </div>
  </dialog></Teleport>
</template>
<style scoped>
.vision-modal{width:min(540px,94vw);max-height:90vh;background:#181922;color:#f3f3fc;border:1px solid #404054;border-radius:16px;padding:0}
.vision-modal::backdrop{background:#05060db3}
.vision-body{padding:20px;display:grid;gap:14px;white-space:pre-wrap;overflow-wrap:anywhere;line-height:1.6}
.vision-body header{display:flex;align-items:center;justify-content:space-between}
.vision-body img{max-width:100%;max-height:28vh;justify-self:center}
.vision-body p{margin:0;color:#c4c4d8}.vision-body [role=alert]{color:#ffb08e}
.vision-body textarea{background:#101118;color:inherit;border:1px solid #42435c;border-radius:8px;padding:10px}
</style>

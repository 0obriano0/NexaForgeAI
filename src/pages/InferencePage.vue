<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { useRoute } from 'vue-router'
import { Box, Cpu, Play, Square, RotateCw, FilePlus2, Send, ScrollText, FolderOpen, CheckCircle2, RefreshCw } from 'lucide-vue-next'
import { useChats } from '../stores/chats'
import { useInference } from '../stores/inference'
import { gb } from '../metrics'
import InstalledInventory from '../components/InstalledInventory.vue'
const c=useChats()
const enginePage=useRoute().path==='/engines'
const ai=useInference()
const busy=computed(()=>c.busy||ai.launching||ai.stopping||ai.checking)
const locked=computed(()=>busy.value||ai.active)
const inventoryRevision=ref(0)
function refresh() {
  inventoryRevision.value++
  void ai.prepare(true)
}
const format=(s:string)=>s.replace(/^\[(\d+)\]/,(_,unix)=>new Date(Number(unix)*1000).toLocaleTimeString('zh-TW',{hour12:false}))
onMounted(()=>ai.prepare())
</script>
<template>
  <div class="inference">
    <div class="row heading">
      <h1>{{ enginePage?'推理引擎':'已安裝模型' }}</h1>
      <button class="button" :disabled="busy" @click="refresh"><RefreshCw :class="{spin:ai.checking}"/>重新整理</button>
    </div>
    <div v-if="ai.error || ai.status?.error" role="alert" class="alert">{{ ai.error || ai.status?.error }}</div>
    <p class="verified" v-if="ai.imported" role="status"><CheckCircle2/>{{ ai.imported }}</p>
    <section class="panel engine-info" v-if="enginePage">
      <div class="row">
        <h2><Cpu/>llama.cpp <small>b13368 · CUDA 13.5</small></h2>
        <button class="button" :disabled="locked" @click="ai.importEngine"><FolderOpen/>匯入引擎</button>
      </div>
      <p>官方來源　github.com/ggml-org/llama.cpp/releases/tag/b13368</p>
      <p>Windows x64 · 1.2.0-dev · 引擎 229.7 MB ＋ CUDA 函式庫 426.3 MB</p>
      <p>llama-b13368-bin-win-cuda-13.5-x64.zip · cudart-llama-bin-win-cuda-13.5-x64.zip</p>
      <p>請將兩個官方 ZIP 解壓到同一個資料夾，再選擇該資料夾。匯入只記住位置。</p>
      <p v-if="ai.engine">{{ ai.engine.dir }}</p>
      <p v-if="ai.pending" class="confirm">即將驗證並使用 {{ ai.pending }}
        <button class="button primary" :disabled="busy" @click="ai.confirmImport">確認匯入</button>
        <button class="button" :disabled="busy" @click="ai.pending=''">取消</button>
      </p>
    </section>
    <section class="panel control">
      <div class="row">
        <h2><Box/>本機模型</h2>
        <button class="button" :disabled="locked" @click="ai.pick"><FilePlus2/>匯入 GGUF</button>
      </div>
      <p>分片 GGUF 請選第一片（00001）。各片須放在同一資料夾，啟動時逐片驗證。</p>
      <p v-for="w in ai.library.warnings" :key="w" class="warning">{{ w }}</p>
      <select v-if="ai.library.models.length" aria-label="選擇 GGUF 模型" :disabled="locked" v-model="ai.selected" @change="ai.reply=undefined; ai.imported=''">
        <option v-for="m in ai.library.models" :key="m.path" :value="m.path">{{ m.name }}<template v-if="m.parts.length>1"> · {{ m.parts.length }} 片合計</template> · {{ (m.sizeBytes/1e6).toFixed(1) }} MB · {{ m.path.split(/[\\/]/).pop() }}</option>
      </select>
      <p v-else>{{ ai.checking?'正在檢查模型庫…':'找不到可用的 GGUF。請匯入本機檔案或檢查儲存位置。' }}</p>
      <p v-if="ai.model" class="file-location">{{ ai.model.path.replaceAll('/','\\') }}</p>
      <details v-if="ai.model && ai.model.parts.length>1">
        <summary>查看 {{ ai.model.parts.length }} 片檔案與 SHA-256</summary>
        <p style="overflow-wrap:anywhere" v-for="part in ai.model.parts" :key="part.path" class="file-location">{{ part.path.split(/[\\/]/).pop() }} · {{ part.sizeBytes.toLocaleString() }} 位元組<br>{{ part.sha256 }}</p>
      </details>
      <div class="capacity">
        <span v-if="ai.model">預估需要 <b>{{ ai.plan.vram.toFixed(2) }} GiB</b></span>
        <span>可用 VRAM <b>{{ gb(ai.free) }}</b></span>
        <span>預估 RAM <b>{{ ai.plan.ram.toFixed(1) }} GiB</b></span>
        <span>上下文 <b>{{ ai.status?.context || c.context }}</b></span>
        <span>回覆上限 <b>{{ c.limit }}</b></span>
        <button type="button" class="reset-text" :disabled="c.busy" @click="c.preferences()">對話設定</button>
      </div>
      <p v-if="ai.plan.expert" class="warning">{{ ai.plan.text }}。專家分載時部分專家權重使用系統記憶體，GPU 仍參與推理。</p>
      <p v-if="ai.plan.layers" class="warning">混合載入，GPU {{ ai.plan.layers }} 層，其他層使用系統記憶體，速度會變慢。</p>
      <p v-if="ai.exceeds && !ai.active" role="alert" class="warning">可用顯示記憶體不足，已阻止啟動。請到對話設定調整分載比例或縮短上下文。</p>
      <p v-if="ai.free==null" class="warning">無法取得可用顯示記憶體，暫時無法啟動。</p>
      <div class="engine-line">
        <span v-if="ai.checking">正在檢查模型與引擎…</span>
        <span v-else-if="ai.engine?.verified" class="verified"><CheckCircle2/>llama.cpp b13368 已驗證</span>
        <span v-else class="warning">{{ ai.engine?.problem || '無法取得引擎。' }}</span>
        <RouterLink v-if="!enginePage" to="/engines">管理引擎</RouterLink>
      </div>
      <div class="engine-line controls">
        <strong :class="{verified:ai.ready}">{{ ai.label }}</strong>
        <span v-if="ai.active">{{ ai.status?.gpu }} · 127.0.0.1:{{ ai.status?.port }} · PID {{ ai.status?.pid }}<template v-if="ai.status?.cpuMoe"> · CPU 分載 {{ ai.status.cpuMoe }} 層專家</template></span>
        <div class="grow"></div>
        <button v-if="!ai.active && !ai.launching" class="button primary" :disabled="!ai.allowStart" @click="ai.start()"><Play/>啟動</button>
        <template v-else>
          <button v-if="ai.ready" class="button" :disabled="busy || ai.asking" @click="ai.start(true)"><RotateCw/>重新啟動</button>
          <button class="button" :disabled="ai.stopping" @click="ai.stop"><Square/>停止</button>
        </template>
      </div>
    </section>
    <section class="panel test-reply">
      <h2><Send/>測試訊息 <small>單次推理，不保存對話</small></h2>
      <form class="row" @submit.prevent="ai.ask">
        <input aria-label="測試訊息" v-model="ai.prompt" placeholder="輸入一句想測試的話" maxlength="1000" :disabled="ai.asking"/>
        <button class="button primary" :disabled="!ai.ready || ai.asking || busy || !ai.prompt.trim()">{{ ai.asking?'生成中…':'送出' }}</button>
      </form>
      <p role="status" class="warning" v-if="ai.reply?.finish==='length'">已達回覆長度上限</p>
      <div class="answer" v-if="ai.reply" role="status"><strong>{{ ai.reply.tokensPerSecond.toFixed(2) }} Tokens/s</strong>{{ ai.reply.text }}</div>
    </section>
    <InstalledInventory v-if="!enginePage" :revision="inventoryRevision" />
    <details class="panel output" :open="enginePage || !!ai.status?.error || !!ai.error">
      <summary><ScrollText/>引擎日誌 <small>最近 {{ ai.logs.length }} 筆</small></summary>
      <p>%LOCALAPPDATA%\studio.nexaforge.desktop\logs\llama-server.log · 上限 256 KiB</p>
      <pre>{{ ai.logs.map(format).reverse().join('\n') || '尚無引擎紀錄' }}</pre>
    </details>
  </div>
</template>

<script setup lang="ts">
import { computed, nextTick, onMounted, ref, watch } from 'vue'
import { ArrowDown, ArrowUp, Download, ImagePlus, Shapes } from 'lucide-vue-next'
import MediaPreview from '../components/creative/MediaPreview.vue'
import StudioMaintenance from '../components/creative/StudioMaintenance.vue'
import { creativeError, creativeMediaType, creativeNames, creativeSize, creativeStates, type CreativeJob, type CreativeKind, type CreativeRequest, useCreative } from '../stores/creative'
import { useInference } from '../stores/inference'
import '../creative.css'

const props = defineProps<{ entry: string }>()
const studio = useCreative()
const inference = useInference()
const pane = ref<'create' | 'works' | 'maintenance'>('create')
const kind = ref<CreativeKind>('image')
const prompt = ref('')
const width = ref<number | ''>(1024), height = ref<number | ''>(1024), count = ref<number | ''>(1)
const random = ref(true), seed = ref<number | ''>(0)
const secondId = ref('')
const sourceId = ref(''), clipToAdd = ref(''), clips = ref<string[]>([])
const showSource = ref(false)
const selectedId = ref('')
const notice = ref('')
const rewriteModel = ref(''), rewritten = ref(''), rewriteError = ref(''), rewriting = ref(false)
const deleteDialog = ref<HTMLDialogElement>()
const deleteTarget = ref<CreativeJob>()
const encoder = new TextEncoder()
const kinds: CreativeKind[] = ['image', 'edit', 'video', 'join', 'mesh', 'turntable']
const presets = [[1024, 1024], [1024, 576], [576, 1024], [1280, 768]] as const
const directions = [
  { key: 'create', title: '創作' }, { key: 'works', title: '作品歷史' }, { key: 'maintenance', title: '安裝與維護' },
] as const
const jobs = computed(() => studio.status?.jobs ?? [])
const jobMap = computed(() => new Map(jobs.value.map(job => [job.id, job])))
const selected = computed(() => selectedId.value ? jobMap.value.get(selectedId.value) : jobs.value[0])
const done = computed(() => jobs.value.filter(job => job.status === 'done'))
const imageSources = computed(() => done.value.filter(job => creativeMediaType(job.ext).startsWith('image/')))
const meshSources = computed(() => done.value.filter(job => job.kind === 'mesh'))
const videoSources = computed(() => done.value.filter(job => job.kind === 'video' || job.kind === 'turntable'))
const sourceChoices = computed(() => kind.value === 'turntable' ? meshSources.value : imageSources.value)
const wantsSource = computed(() => ['edit', 'video', 'mesh', 'turntable'].includes(kind.value))
const source = computed(() => sourceChoices.value.find(job => job.id === sourceId.value))
const usesPrompt = computed(() => ['image', 'edit', 'video'].includes(kind.value))
const imageSize = computed(() => kind.value === 'image' || kind.value === 'edit')
const models = computed(() => inference.library.models)
const promptBytes = computed(() => encoder.encode(prompt.value.trim()).length)
const canUseStudio = computed(() => !!studio.status?.install.ready && !studio.status?.maintenance.active && !studio.statusError)
const issue = computed(() => {
  if (usesPrompt.value && !prompt.value.trim()) return '請輸入創作提示詞。'
  if (usesPrompt.value && promptBytes.value > 6000) return '提示詞最多 6,000 位元組，請縮短內容。'
  if (kind.value === 'edit' && secondId.value && (secondId.value===sourceId.value || !imageSources.value.some(job=>job.id===secondId.value))) return '請為第二張參考圖選擇另一件可用的圖片，或改用單圖。'
  if (wantsSource.value && !source.value) return kind.value === 'turntable' ? '請選擇已完成的 3D 作品。' : '請選擇已完成的圖片。'
  if (kind.value === 'join' && (clips.value.length < 2 || clips.value.length > 16 || clips.value.some(id => !videoSources.value.some(job => job.id === id)))) return '請依播放順序選擇 2 至 16 段已完成的影片。'
  if (imageSize.value && ![width.value, height.value].every(n => typeof n === 'number' && n >= 512 && n <= 1280 && n % 32 === 0)) return '寬與高須為 512 至 1280 間的 32 倍數。'
  if (imageSize.value && (!Number.isInteger(count.value) || Number(count.value) < 1 || Number(count.value) > 4)) return '張數須為 1 至 4。'
  if (kind.value !== 'join' && !random.value && (!Number.isInteger(seed.value) || Number(seed.value) < 0 || Number(seed.value) > 4294967295)) return '種子須為 0 至 4294967295 間的整數。'
  return ''
})

watch(() => props.entry, entry => {
  pane.value = 'create'
  kind.value = entry === '/videos' ? 'video' : 'image'
}, { immediate: true })
watch([kind, sourceId], () => { showSource.value = false })
watch(models, items => {
  if (!items.some(item => item.path === rewriteModel.value)) rewriteModel.value = items[0]?.path ?? ''
}, { immediate: true })
onMounted(() => { void inference.scan().catch(() => { rewriteError.value = '無法取得已安裝的聊天模型。' }) })

function title(job: CreativeJob) {
  return `${creativeNames[job.kind]} · ${job.id.slice(-6)}`
}

function selectPane(next: typeof pane.value) { notice.value = ''; pane.value = next }
function openWork(id: string) { selectedId.value = id; selectPane('works') }
function openCreate(next: CreativeKind, id = '') {
  kind.value = next
  secondId.value = ''
  sourceId.value = id
  selectPane('create')
}
function addClip() {
  if (clips.value.length >= 16 || !videoSources.value.some(job => job.id === clipToAdd.value)) return
  clips.value.push(clipToAdd.value)
  clipToAdd.value = ''
}
function moveClip(index: number, offset: number) {
  const at = index + offset
  if (at < 0 || at >= clips.value.length) return
  const clip = clips.value[index]
  clips.value[index] = clips.value[at]
  clips.value[at] = clip
}
function redo(job: CreativeJob) {
  if (job.kind === 'import') return
  openCreate(job.kind, job.inputs[0] ?? '')
  if (job.kind === 'edit') secondId.value = job.inputs[1] ?? ''
  prompt.value = job.prompt
  if (job.kind === 'join') clips.value = [...job.inputs]
  if (job.kind === 'image' || job.kind === 'edit') { width.value = job.width; height.value = job.height; count.value = 1 }
  random.value = false
  seed.value = job.seed
  notice.value = '已帶入原作品設定，確認後即可重新送出。'
}
async function submit() {
  if (issue.value || !canUseStudio.value || studio.pending) return
  const wide = kind.value === 'video' || kind.value === 'join'
  const request: CreativeRequest = {
    kind: kind.value, prompt: usesPrompt.value ? prompt.value.trim() : '',
    seed: kind.value === 'join' ? 0 : random.value ? crypto.getRandomValues(new Uint32Array(1))[0] : Number(seed.value),
    width: imageSize.value ? Number(width.value) : wide ? 1024 : 512,
    height: imageSize.value ? Number(height.value) : wide ? 576 : kind.value === 'mesh' ? 512 : 288,
    inputs: kind.value === 'join' ? [...clips.value] : wantsSource.value ? (kind.value==='edit' && secondId.value ? [sourceId.value,secondId.value] : [sourceId.value]) : [],
    count: imageSize.value ? Number(count.value) : 1,
  }
  const ids = await studio.submit(request)
  if (ids?.length) { openWork(ids[0]); notice.value = `已加入 ${ids.length} 件工作。` }
}
async function importImage() {
  const id = await studio.importImage()
  if (!id) return
  if (pane.value === 'create' && wantsSource.value && kind.value !== 'turntable') sourceId.value = id
  else openWork(id)
  notice.value = '已匯入圖片。'
}
async function rewrite() {
  if (rewriting.value || !rewriteModel.value || !promptBytes.value || promptBytes.value > 6000) return
  rewriting.value = true
  rewriteError.value = ''
  rewritten.value = ''
  try {
    rewritten.value = (await studio.rewrite(rewriteModel.value, prompt.value.trim())).trim()
    if (!rewritten.value) rewriteError.value = '改寫沒有回傳文字，請再試一次。'
  } catch (cause) { rewriteError.value = creativeError(cause, '無法改寫提示詞。') }
  finally { rewriting.value = false }
}
async function exportWork(id: string) {
  notice.value = ''
  const result = await studio.exportMedia(id)
  if (result !== undefined) notice.value = result ? '作品已匯出。' : '已取消匯出。'
}
async function confirmDelete(job: CreativeJob) {
  deleteTarget.value = job
  await nextTick()
  if (!deleteDialog.value?.open) deleteDialog.value?.showModal()
}
async function deleteWork() {
  const id = deleteTarget.value?.id
  if (!id || studio.pending) return
  await studio.remove(id)
  if (!studio.error) {
    if (selectedId.value === id) selectedId.value = ''
    deleteDialog.value?.close()
    notice.value = '已刪除作品。'
  }
}
</script>

<template>
  <div class="creative-studio" data-testid="creative-studio">
    <div class="creative-heading"><Shapes aria-hidden="true" /><h1>創作工作室</h1><span class="creative-badge">本機創作</span></div>
    <div class="creative-tabs" aria-label="工作室區域">
      <button v-for="tab in directions" :key="tab.key" type="button" :data-testid="'studio-tab-' + tab.key" :aria-pressed="pane === tab.key" @click="selectPane(tab.key)">{{ tab.title }}</button>
    </div>
    <p v-if="studio.statusError" class="creative-warning" role="alert">{{ studio.statusError }}</p>
    <p v-if="studio.status?.warning" class="creative-warning" role="status">{{ studio.status.warning }}</p>
    <p v-if="studio.error" class="creative-warning" role="alert">{{ studio.error }}</p>
    <p v-if="notice" class="creative-notice" role="status">{{ notice }}</p>

    <details v-if="studio.queue.length" class="panel creative-queue" data-testid="studio-queue" open>
      <summary>創作佇列 · {{ studio.queue.filter(job => job.status === 'running').length }} 件執行中，{{ studio.queue.filter(job => job.status === 'queued').length }} 件排隊中</summary>
      <div v-for="job in studio.queue" :key="job.id" class="creative-queue-item">
        <button type="button" class="creative-text-button" @click="openWork(job.id)">{{ title(job) }}</button>
        <div class="creative-progress"><span>{{ job.stage || creativeStates[job.status] }} · {{ job.percent }}%</span><progress max="100" :value="job.percent" :aria-label="title(job) + ' 進度'" /></div>
        <button type="button" class="button" data-testid="studio-cancel" :disabled="studio.pending" @click="studio.cancel(job.id)">取消</button>
      </div>
    </details>

    <StudioMaintenance v-if="pane === 'maintenance'" />

    <section v-else-if="pane === 'create'" class="panel creative-panel creative-compose" aria-label="創作設定">
      <div class="creative-section-heading"><h2>創作設定</h2><button class="button" data-testid="studio-import" type="button" :disabled="!studio.status || studio.pending" @click="importImage"><ImagePlus aria-hidden="true" />匯入圖片</button></div>
      <p v-if="!studio.status && !studio.statusError" role="status">正在讀取創作工作室…</p>
      <p v-else-if="studio.status && !studio.status.install.ready" class="creative-warning">創作環境尚未就緒。<button type="button" class="creative-text-button" @click="selectPane('maintenance')">前往安裝與維護</button></p>
      <div class="creative-modes" aria-label="創作類型">
        <button v-for="mode in kinds" :key="mode" type="button" :aria-pressed="kind === mode" :data-testid="'studio-mode-' + mode" @click="kind = mode">{{ creativeNames[mode] }}</button>
      </div>
      <form class="creative-form" @submit.prevent="submit">
        <p v-if="kind === 'video'">1024 × 576 · 16 fps · 5 秒。RTX 5080 實測約 2 分 18 秒，實際時間視負載而異。</p>
        <p v-else-if="kind === 'mesh'">TRELLIS.2 · 請選擇白底、單一物件的圖片。實測約 73 秒，實際時間視負載而異。</p>
        <p v-else-if="kind === 'turntable'">將 3D 作品轉成一圈、約 5 秒的影片。</p>
        <p v-else-if="kind === 'join'">依照下列順序接成 16:9 MP4。</p>
        <p v-else>圖片中的文字可能不準，請核對作品中的文字與細節。</p>

        <template v-if="wantsSource">
          <label class="creative-field">{{ kind === 'turntable' ? '3D 來源作品' : '圖片來源' }}
            <select v-model="sourceId" data-testid="studio-source" aria-label="選擇來源作品">
              <option value="">選擇來源作品</option>
              <option v-if="sourceId && !source" :value="sourceId">原來源已無法取得</option>
              <option v-for="job in sourceChoices" :key="job.id" :value="job.id">{{ title(job) }}{{ job.prompt ? ' · ' + job.prompt : '' }}</option>
            </select>
          </label>
          <label class="creative-field" v-if="kind==='edit'">第二張參考圖（選用）
            <select v-model="secondId" data-testid="studio-source-extra">
              <option value="">單圖修改</option>
              <option v-if="secondId && !imageSources.some(job=>job.id===secondId)" :value="secondId">原來源已無法取得</option>
              <option v-for="job in imageSources" :key="job.id" :value="job.id" :disabled="job.id===sourceId">{{ title(job) }} · {{ job.prompt }}</option>
            </select>
          </label>
          <button v-if="source" type="button" class="creative-text-button" :aria-expanded="showSource" @click="showSource = !showSource">{{ showSource ? '收合來源預覽' : '預覽來源' }}</button>
          <MediaPreview v-if="source && showSource" :job="source" />
          <MediaPreview v-if="showSource && kind==='edit' && secondId && jobMap.has(secondId)" :job="jobMap.get(secondId)!" />
        </template>

        <template v-if="kind === 'join'">
          <div class="creative-inline">
            <label class="creative-field">加入影片<select v-model="clipToAdd" data-testid="studio-clip-select" aria-label="選擇接片影片"><option value="">選擇影片片段</option><option v-for="job in videoSources" :key="job.id" :value="job.id">{{ title(job) }}{{ job.prompt ? ' · ' + job.prompt : '' }}</option></select></label>
            <button type="button" class="button" data-testid="studio-clip-add" :disabled="!clipToAdd || clips.length >= 16" @click="addClip">加入片段</button>
          </div>
          <ol class="creative-clips" data-testid="studio-clip-order" aria-label="播放順序">
            <li v-for="(id, index) in clips" :key="index"><span>{{ index + 1 }}. {{ jobMap.has(id) ? title(jobMap.get(id)!) : '影片已無法取得' }}</span><div class="creative-actions">
              <button type="button" class="button" :aria-label="'上移片段 ' + (index + 1)" :disabled="index === 0" @click="moveClip(index, -1)"><ArrowUp aria-hidden="true" /></button>
              <button type="button" class="button" :aria-label="'下移片段 ' + (index + 1)" :disabled="index === clips.length - 1" @click="moveClip(index, 1)"><ArrowDown aria-hidden="true" /></button>
              <button type="button" class="button" :aria-label="'移除片段 ' + (index + 1)" @click="clips.splice(index, 1)">移除</button>
            </div></li>
          </ol>
        </template>

        <template v-if="usesPrompt">
          <label class="creative-field">提示詞<textarea v-model="prompt" data-testid="studio-prompt" aria-label="創作提示詞" rows="3" :placeholder="kind === 'video' ? '描述物件動作或鏡頭運動' : kind === 'edit' ? '描述要修改與保留的內容' : '描述主體、場景與構圖'" /></label>
          <details class="creative-rewrite">
            <summary>用聊天模型改寫提示詞</summary>
            <div class="creative-inline"><label class="creative-field">聊天模型<select v-model="rewriteModel" data-testid="studio-rewrite-model" aria-label="改寫使用的聊天模型" :disabled="rewriting || !models.length"><option v-if="!models.length" value="">無法取得聊天模型</option><option v-for="item in models" :key="item.path" :value="item.path">{{ item.name }}</option></select></label><button type="button" class="button" data-testid="studio-rewrite" :disabled="rewriting || !rewriteModel || !promptBytes || promptBytes > 6000" @click="rewrite">{{ rewriting ? '正在改寫…' : '改寫提示詞' }}</button></div>
            <p v-if="rewriteError" class="creative-warning" role="alert">{{ rewriteError }}</p>
            <div v-if="rewritten" class="creative-rewrite-result" data-testid="studio-rewrite-preview"><strong>改寫預覽</strong><p>{{ rewritten }}</p><button type="button" class="button" data-testid="studio-rewrite-use" @click="prompt = rewritten; rewritten = ''">採用改寫</button></div>
          </details>
        </template>

        <div v-if="imageSize" class="creative-actions" aria-label="常用尺寸">
          <button v-for="[w, h] in presets" :key="w + '×' + h" type="button" class="button" :aria-pressed="width === w && height === h" :data-testid="'studio-preset-' + w + 'x' + h" @click="width = w; height = h">{{ w }} × {{ h }}</button>
        </div>
        <div v-if="imageSize" class="creative-numbers">
          <label class="creative-field">寬度<input v-model.number="width" data-testid="studio-width" type="number" min="512" max="1280" step="32" /></label>
          <label class="creative-field">高度<input v-model.number="height" data-testid="studio-height" type="number" min="512" max="1280" step="32" /></label>
          <label class="creative-field">張數<input v-model.number="count" data-testid="studio-count" type="number" min="1" max="4" /></label>
        </div>
        <div v-if="kind !== 'join'" class="creative-seed">
          <label><input v-model="random" data-testid="studio-random-seed" type="checkbox" /> 隨機種子</label>
          <label v-if="!random" class="creative-field">固定種子<input v-model.number="seed" data-testid="studio-seed" type="number" min="0" max="4294967295" step="1" /></label>
        </div>
        <div class="creative-actions creative-actions-end">
          <p v-if="issue" role="status">{{ issue }}</p>
          <button type="submit" class="button primary" data-testid="studio-submit" :disabled="!!issue || !canUseStudio || studio.pending">加入創作佇列</button>
        </div>
      </form>
    </section>

    <section v-else class="creative-works" data-testid="studio-history" aria-label="作品歷史">
      <div class="panel creative-panel creative-history">
        <div class="creative-section-heading"><h2>作品歷史</h2><button type="button" class="button" data-testid="studio-import" :disabled="!studio.status || studio.pending" @click="importImage">匯入圖片</button></div>
        <p v-if="!jobs.length">{{ studio.status ? '還沒有作品。' : '尚無可顯示的作品資料。' }}</p>
        <ul v-else><li v-for="job in jobs" :key="job.id"><button type="button" data-testid="studio-work-item" :data-job-id="job.id" :aria-pressed="selected?.id === job.id" @click="openWork(job.id)"><strong>{{ title(job) }}</strong><span>{{ creativeStates[job.status] }}</span><small v-if="job.prompt">{{ job.prompt }}</small></button></li></ul>
      </div>
      <article v-if="selected" class="panel creative-panel creative-work" data-testid="studio-work-detail">
        <div class="creative-section-heading"><h2>{{ title(selected) }}</h2><span class="creative-badge" :data-state="selected.status">{{ creativeStates[selected.status] }}</span></div>
        <p v-if="selected.stage">{{ selected.stage }}<template v-if="['queued','running'].includes(selected.status)"> · {{ selected.percent }}%</template></p>
        <p v-if="selected.error" class="creative-warning" role="alert">{{ selected.error }}</p>
        <MediaPreview v-if="selected.status === 'done'" :job="selected" />
        <dl class="creative-metadata">
          <div v-if="selected.model"><dt>模型</dt><dd>{{ selected.model }}</dd></div>
          <div v-if="selected.kind !== 'import'"><dt>種子</dt><dd>{{ selected.seed }}</dd></div>
          <div v-if="selected.width && selected.height"><dt>尺寸</dt><dd>{{ selected.width }} × {{ selected.height }}</dd></div>
          <div v-if="selected.steps"><dt>步數</dt><dd>{{ selected.steps }}</dd></div>
          <div v-if="selected.kind === 'mesh' && selected.status === 'done'"><dt>面數</dt><dd>{{ selected.faces?.toLocaleString('zh-TW') ?? '無法取得' }}</dd></div>
          <div v-if="selected.seconds > 0"><dt>處理耗時</dt><dd>{{ selected.seconds.toLocaleString('zh-TW', { maximumFractionDigits: 1 }) }} 秒</dd></div>
          <div v-if="selected.bytes > 0"><dt>大小</dt><dd>{{ creativeSize(selected.bytes) }}</dd></div>
          <div v-if="selected.created"><dt>時間</dt><dd>{{ new Date(selected.created).toLocaleString('zh-TW') }}</dd></div>
        </dl>
        <details v-if="selected.prompt || selected.inputs.length" class="creative-rewrite"><summary>提示詞與來源</summary><p>{{ selected.prompt }}</p><ol v-if="selected.inputs.length"><li v-for="(input, index) in selected.inputs" :key="index"><button v-if="jobMap.has(input)" type="button" class="creative-text-button" @click="openWork(input)">{{ title(jobMap.get(input)!) }}</button><span v-else>來源 {{ input }} 已無法取得</span></li></ol></details>
        <div class="creative-actions">
          <button v-if="selected.status === 'done'" type="button" class="button primary" data-testid="studio-export" :disabled="studio.pending" @click="exportWork(selected.id)"><Download aria-hidden="true" />匯出</button>
          <template v-if="selected.status === 'done' && creativeMediaType(selected.ext).startsWith('image/')">
            <button type="button" class="button" data-testid="studio-use-edit" @click="openCreate('edit', selected.id)">修改這張圖</button>
            <button type="button" class="button" data-testid="studio-use-video" @click="openCreate('video', selected.id)">轉成影片</button>
            <button type="button" class="button" data-testid="studio-use-mesh" @click="openCreate('mesh', selected.id)">轉成 3D</button>
          </template>
          <button v-if="selected.status === 'done' && selected.kind === 'mesh'" type="button" class="button" data-testid="studio-use-turntable" @click="openCreate('turntable', selected.id)">製作轉台影片</button>
          <button v-if="selected.kind !== 'import' && !['queued','running'].includes(selected.status)" type="button" class="button" data-testid="studio-redo" @click="redo(selected)">重做</button>
          <button v-if="!['queued','running'].includes(selected.status)" type="button" class="button creative-destructive" data-testid="studio-delete" :disabled="studio.pending" @click="confirmDelete(selected)">刪除</button>
        </div>
      </article>
    </section>

    <div class="creative-footnote" aria-label="其他創作工具">
      <span><RouterLink to="/voice">語音工作室</RouterLink><small>開發中</small></span>
      <span><RouterLink to="/workflow">工作流程</RouterLink><small>開發中</small></span>
    </div>
    <dialog ref="deleteDialog" class="creative-dialog" aria-labelledby="creative-delete-title" @cancel="studio.pending && $event.preventDefault()">
      <div class="creative-dialog-body"><h2 id="creative-delete-title">確認刪除作品</h2><p v-if="deleteTarget">將刪除 {{ title(deleteTarget) }} 及其歷史紀錄。</p><p v-if="studio.error" class="creative-warning" role="alert">{{ studio.error }}</p><div class="creative-actions creative-actions-end"><button type="button" class="button" autofocus :disabled="studio.pending" @click="deleteDialog?.close()">返回</button><button type="button" class="button creative-destructive" data-testid="studio-delete-confirm" :disabled="studio.pending" @click="deleteWork">確認刪除</button></div></div>
    </dialog>
  </div>
</template>

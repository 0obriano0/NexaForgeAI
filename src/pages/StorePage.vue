<script setup lang="ts">
import { computed, nextTick, onMounted, ref } from 'vue'
import { ArrowDownToLine, ChevronDown, CircleHelp, Database, MessageSquare, Search, Store } from 'lucide-vue-next'
import type { Offer, Task } from '../api/store'
import { fit, recommend } from '../storeFit'
import { useChats } from '../stores/chats'
import { canCancelDownload, canClearDownload, canRetryCleanup, storeErrorText, useModelStore } from '../stores/store'
import { useStudioStore } from '../stores/studio'
import '../store.css'

const catalog = useModelStore()
const studio = useStudioStore()
const chats = useChats()
const query = ref('')
const expanded = ref(new Set<string>())
const queue = ref<HTMLDetailsElement>()
const dialog = ref<HTMLDialogElement>()
const cleanupDialog = ref<HTMLDialogElement>()
const cleanupSelection = ref<{ key: string; mode: 'cancel' | 'clear' }>()
const cleanupDialogError = ref('')
const selected = ref<Offer>()
const dialogError = ref('')
const actionError = ref('')
const retryErrors = ref(new Map<string, string>())
const openingChat = ref('')
const isSearch = computed(() => !!catalog.submittedQuery)
const result = computed(() => isSearch.value ? catalog.results : catalog.home)
const fetching = computed(() => isSearch.value ? catalog.searching : catalog.homeLoading)
const resultError = computed(() => isSearch.value ? catalog.searchError : catalog.homeError)
const selectedPending = computed(() => !!selected.value && catalog.pending.has(selected.value.key))
const selectedIssue = computed(() => {
  const offer = selected.value
  if (!offer) return ''
  if (installedPath(offer)) return '此版本已安裝。'
  if (queued(offer)) return '此版本已有下載任務。'
  return downloadIssue(offer)
})
const cleanupTask = computed(() => {
  const selection = cleanupSelection.value
  return selection && catalog.taskFor.get(selection.key)
})
const cleanupPending = computed(() => !!cleanupSelection.value && catalog.pending.has(cleanupSelection.value.key))
const cleanupIssue = computed(() => {
  const task = cleanupTask.value
  if (catalog.statusError) return '無法確認目前的下載狀態。'
  if (!task) return '找不到這筆下載。'
  if (cleanupSelection.value?.mode === 'clear') {
    return canClearDownload(task) ? '' : task.cleanupError || '目前沒有可清除的片段。'
  }
  return canCancelDownload(task) ? '' : '這筆下載的狀態已變更。'
})

const taskLabels: Record<string, string> = {
  queued: '排隊中', downloading: '下載中', verifying: '驗證中', paused: '已暫停',
  error: '下載失敗', completed: '已完成', canceled: '已取消',
}
const fitTones = { 順暢: 'good', 可以跑但較慢: 'caution', 不建議: 'poor', 未確認: 'unknown' }
const publisherLabels: Record<string, string> = { official: '原廠發布', conversion: '轉檔發布' }
const supportLabels: Record<string, string> = { supported: '支援', unsupported: '不支援' }
const commercialLabels: Record<string, string> = { yes: '可商用', no: '不可商用', conditional: '符合授權條件可商用' }
const countFormat = new Intl.NumberFormat('zh-TW')
const sizeFormat = new Intl.NumberFormat('zh-TW', { maximumFractionDigits: 2 })

const groups = computed(() => {
  const byRepo = new Map<string, Offer[]>()
  for (const offer of result.value?.offers ?? []) {
    const installed = installedPath(offer)
    const version = installed === offer.installed ? offer : { ...offer, installed }
    const versions = byRepo.get(offer.repo)
    if (versions) versions.push(version)
    else byRepo.set(offer.repo, [version])
  }
  const hw = studio.snapshot
  return [...byRepo].map(([repo, offers]) => {
    const featured = recommend(offers, hw)
    return {
      repo,
      featured,
      variants: [featured, ...offers.filter(offer => offer.key !== featured.key)]
        .map(offer => ({ offer, fit: fit(offer, hw) })),
    }
  })
})

const occupied = computed(() => {
  const hw = studio.snapshot
  const values: string[] = []
  if (hw?.vramTotal != null && hw.vramFree != null) values.push(`VRAM 目前占用 ${sizeFormat.format(Math.max(0, hw.vramTotal - hw.vramFree))} GiB`)
  if (hw?.ramTotal != null && hw.ramFree != null) values.push(`RAM 目前占用 ${sizeFormat.format(Math.max(0, hw.ramTotal - hw.ramFree))} GiB`)
  return values.join(' · ')
})

onMounted(() => { void catalog.open() })

function bytes(value: number) {
  if (value >= 1e9) return `${sizeFormat.format(value / 1e9)} GB`
  if (value >= 1e6) return `${sizeFormat.format(value / 1e6)} MB`
  if (value >= 1e3) return `${sizeFormat.format(value / 1e3)} KB`
  return `${countFormat.format(value)} B`
}

function updated(value: string | null) {
  const date = value ? new Date(value) : undefined
  return date && Number.isFinite(date.getTime()) ? date.toLocaleDateString('zh-TW') : '無法取得'
}

function taskLabel(task: Task) {
  return Object.hasOwn(taskLabels, task.state) ? taskLabels[task.state] : '狀態未確認'
}

function statusLabel(labels: Record<string, string>, key: string) {
  return Object.hasOwn(labels, key) ? labels[key] : '未確認'
}

function progress(task: Task) {
  return task.total > 0 ? Math.min(100, Math.floor(100 * task.received / task.total)) : undefined
}

function eta(task: Task) {
  if (task.state !== 'downloading' || task.speed <= 0 || task.total <= task.received) return ''
  const seconds = Math.ceil((task.total - task.received) / task.speed)
  if (seconds < 60) return `預估剩 ${seconds} 秒`
  const minutes = Math.ceil(seconds / 60)
  if (minutes < 60) return `預估剩 ${minutes} 分鐘`
  return `預估剩 ${Math.floor(minutes / 60)} 小時 ${minutes % 60} 分鐘`
}

function installedPath(offer: Offer) {
  const task = catalog.taskFor.get(offer.key)
  return offer.installed || (task?.state === 'completed' ? task.installed : null)
}

function queued(offer: Offer) {
  const task = catalog.taskFor.get(offer.key)
  return !!task && (task.cleaning || ['queued', 'downloading', 'verifying', 'paused', 'error'].includes(task.state))
}

function downloadIssue(offer: Offer) {
  if (offer.blocked) return offer.blocked
  if (offer.support === 'unsupported') return '目前引擎不支援這個模型架構。'
  if (!offer.destination) return '無法取得下載目的地，請檢查儲存位置。'
  if (!(offer.sizeBytes > 0)) return '無法取得檔案大小。'
  return ''
}

function search() {
  if (!query.value.trim()) return
  expanded.value.clear()
  void catalog.search(query.value)
}

function showHome() {
  query.value = ''
  expanded.value.clear()
  catalog.clearSearch()
}

function toggleVariants(repo: string) {
  if (expanded.value.has(repo)) expanded.value.delete(repo)
  else expanded.value.add(repo)
}

function showQueue() {
  if (!queue.value) return
  queue.value.open = true
  queue.value.scrollIntoView({ block: 'start' })
  queue.value.querySelector('summary')?.focus({ preventScroll: true })
}

async function confirmDownload(offer: Offer) {
  if (dialog.value?.open || installedPath(offer) || queued(offer) || downloadIssue(offer) || catalog.pending.has(offer.key)) return
  selected.value = offer
  dialogError.value = ''
  await nextTick()
  dialog.value?.showModal()
}

async function download() {
  const offer = selected.value
  if (!offer || selectedIssue.value || selectedPending.value) return
  dialogError.value = ''
  try {
    await catalog.changeTask(offer.key)
    dialog.value?.close()
    showQueue()
  } catch (error) {
    dialogError.value = storeErrorText(error, '無法加入下載佇列。')
  }
}

function onDialogCancel(event: Event) {
  if (selectedPending.value) event.preventDefault()
}

async function taskAction(task: Task, action: 'pause' | 'resume') {
  actionError.value = ''
  try {
    await catalog.changeTask(task.key, action)
  } catch (error) {
    actionError.value = storeErrorText(error, '無法變更下載狀態。')
  }
}

async function retryCleanup(task: Task) {
  retryErrors.value.delete(task.key)
  try {
    await catalog.changeTask(task.key, 'retry')
  } catch (error) {
    retryErrors.value.set(task.key, storeErrorText(error, '無法重新檢查未完成的片段。'))
  }
}

async function openCleanup(task: Task, mode: 'cancel' | 'clear') {
  if (cleanupDialog.value?.open || catalog.statusError || catalog.pending.has(task.key)) return
  if (!(mode === 'clear' ? canClearDownload(task) : canCancelDownload(task))) return
  cleanupSelection.value = { key: task.key, mode }
  cleanupDialogError.value = ''
  await nextTick()
  cleanupDialog.value?.showModal()
}

async function confirmCleanup(action: 'cancel' | 'discard' | 'clear') {
  const selection = cleanupSelection.value
  if (!selection || cleanupPending.value || cleanupIssue.value) return
  if ((selection.mode === 'clear') !== (action === 'clear')) return
  cleanupDialogError.value = ''
  actionError.value = ''
  try {
    await catalog.changeTask(selection.key, action)
    cleanupDialog.value?.close()
    queue.value?.querySelector('summary')?.focus({ preventScroll: true })
  } catch (error) {
    cleanupDialogError.value = storeErrorText(error, '無法處理未完成的下載。')
  }
}

async function startChat(path: string | null | undefined) {
  if (!path || openingChat.value) return
  openingChat.value = path
  actionError.value = ''
  try {
    await chats.chatWithModel(path)
  } catch (error) {
    actionError.value = storeErrorText(error, '無法開啟對話。')
  } finally {
    openingChat.value = ''
  }
}
</script>

<template>
  <div class="store-page">
    <section class="store-intro" aria-labelledby="store-title">
      <div class="store-intro-heading">
        <span class="store-emblem"><Store aria-hidden="true" /></span>
        <div><h1 id="store-title">模型商店</h1><p>尋找適合這部電腦的本機 GGUF 對話模型。</p></div>
        <span class="store-connection" :data-state="catalog.connection" role="status">{{
          catalog.connection === 'online' ? 'Hugging Face 已連線' : catalog.connection === 'offline' ? '離線' : '正在檢查連線…'
        }}</span>
      </div>
      <form class="store-search" @submit.prevent="search">
        <label class="store-search-field">
          <Search aria-hidden="true" />
          <input v-model="query" type="search" aria-label="搜尋 Hugging Face" placeholder="搜尋 Hugging Face 的模型名稱或發布者" />
        </label>
        <button type="submit" class="button primary" :disabled="!query.trim() || catalog.searching">{{ catalog.searching ? '搜尋中…' : '搜尋' }}</button>
      </form>
      <p v-if="catalog.connection === 'offline'" class="store-warning">{{ catalog.connectionError }} 仍可查看內建推薦，搜尋與下載需要連線。</p>
    </section>

    <details ref="queue" class="store-queue">
      <summary><ArrowDownToLine aria-hidden="true" /><strong>下載佇列</strong><span>{{ catalog.downloadLabel }}</span><ChevronDown class="store-disclosure" aria-hidden="true" /></summary>
      <div class="store-queue-body">
        <p v-if="catalog.statusError" class="store-warning" role="status">{{ catalog.statusError }}</p>
        <p v-if="catalog.scanError" class="store-warning" role="status">{{ catalog.scanError }}</p>
        <template v-if="catalog.tasks?.length">
          <ul class="store-tasks">
            <li v-for="task in catalog.tasks" :key="task.key" class="store-task">
              <div class="store-task-heading"><strong>{{ task.title }}</strong><span>{{ task.quant }}</span><span class="store-task-state" :data-state="task.state">{{ taskLabel(task) }}</span></div>
              <progress v-if="task.state !== 'canceled' && task.total > 0" :aria-label="`${task.title} 下載進度`" :max="task.total" :value="Math.min(task.received, task.total)"></progress>
              <div v-if="task.state !== 'canceled'" class="store-task-info">
                <span>{{ bytes(task.received) }} / {{ task.total > 0 ? bytes(task.total) : '無法取得' }}</span>
                <span v-if="progress(task) !== undefined">{{ progress(task) }}%</span>
                <template v-if="task.state === 'downloading'"><span>{{ task.speed > 0 ? `${bytes(task.speed)}/秒` : '正在量測速度' }}</span><span v-if="eta(task)">{{ eta(task) }}</span></template>
              </div>
              <p v-if="task.error" class="store-warning">{{ task.error }}</p>
              <div v-if="task.cleaning || task.state === 'canceled'" class="store-task-cleanup" role="status">
                <p v-if="task.cleaning">正在等待下載檔案關閉或清除片段…</p>
                <template v-else>
                  <p v-if="task.cleanupError" class="store-warning">無法安全清除。{{ task.cleanupError }}</p>
                  <p v-else-if="Number.isFinite(task.retainedBytes) && task.retainedBytes > 0" :title="`${countFormat.format(task.retainedBytes)} 位元組`">未完成檔案占用 {{ bytes(task.retainedBytes) }}</p>
                  <p v-else>{{ task.retainedBytes === 0 ? '未保留未完成的檔案。' : '無法取得未完成檔案的大小。' }}</p>
                </template>
                <p v-if="canRetryCleanup(task)">重試只會重新檢查片段，不會刪除檔案。</p>
              </div>
              <p v-if="canRetryCleanup(task) && retryErrors.has(task.key)" class="store-warning" role="alert">{{ retryErrors.get(task.key) }}</p>
              <div class="store-task-actions">
                <button v-if="['queued', 'downloading'].includes(task.state)" class="button" type="button" :disabled="catalog.pending.has(task.key)" @click="taskAction(task, 'pause')">暫停</button>
                <button v-if="['paused', 'error'].includes(task.state)" class="button" type="button" :disabled="catalog.pending.has(task.key)" @click="taskAction(task, 'resume')">續傳</button>
                <button v-if="canCancelDownload(task)" class="button" type="button" :disabled="catalog.pending.has(task.key) || !!catalog.statusError" @click="openCleanup(task, 'cancel')">取消</button>
                <button v-if="canClearDownload(task)" class="button" type="button" :disabled="catalog.pending.has(task.key) || !!catalog.statusError" @click="openCleanup(task, 'clear')">清除片段</button>
                <button v-if="canRetryCleanup(task)" class="button" type="button" :disabled="catalog.pending.has(task.key) || !!catalog.statusError" @click="retryCleanup(task)">{{ catalog.pending.has(task.key) ? '重新檢查中…' : '重試' }}</button>
                <button v-if="task.state === 'completed' && task.installed" class="button primary" type="button" :disabled="!!openingChat || chats.busy" @click="startChat(task.installed)"><MessageSquare aria-hidden="true" />開始聊天</button>
              </div>
            </li>
          </ul>
          <p class="store-queue-note">程式重開後，可手動續傳已暫停的下載。</p>
        </template>
        <p v-else-if="!catalog.statusError">{{ catalog.tasks ? '目前沒有下載任務。' : '正在讀取下載任務…' }}</p>
      </div>
    </details>
    <p v-if="actionError" class="store-feedback store-warning" role="alert">{{ actionError }}</p>

    <section class="store-results" aria-labelledby="store-results-title">
      <div class="store-results-heading">
        <div>
          <h2 id="store-results-title">{{ isSearch ? '搜尋結果' : '內建推薦' }}</h2>
          <p v-if="isSearch">{{ catalog.submittedQuery }}</p>
          <p v-else>內建資料更新於 2026/12/24</p>
        </div>
        <button v-if="isSearch" class="button" type="button" @click="showHome">返回內建推薦</button>
      </div>
      <p v-if="occupied" class="store-memory"><CircleHelp aria-hidden="true" />{{ occupied }}。評估會隨可用記憶體變動。</p>
      <p v-if="result?.warning" class="store-feedback store-warning" role="status">{{ result.warning }}</p>
      <p v-if="resultError" class="store-feedback store-warning" role="alert">{{ resultError }} <button v-if="!isSearch && !fetching" type="button" class="button" @click="catalog.loadHome()">重新讀取</button></p>
      <p v-if="fetching" class="store-feedback" role="status">{{ isSearch ? '正在搜尋 Hugging Face…' : '正在讀取內建推薦…' }}</p>
      <p v-else-if="!resultError && result && !groups.length" class="store-feedback" role="status">{{ isSearch ? '沒有找到符合的 GGUF 模型，請試試其他關鍵字。' : '無法取得內建推薦。' }}</p>

      <div v-if="groups.length" class="store-cards">
        <article v-for="group in groups" :key="group.repo" class="store-card">
          <div class="store-card-heading">
            <span class="store-model-emblem"><Database aria-hidden="true" /></span>
            <div><h3>{{ group.featured.title || group.repo }}</h3><p>{{ group.repo }}</p></div>
          </div>
          <p v-if="group.featured.description" class="store-description">{{ group.featured.description }}</p>
          <dl class="store-meta">
            <div><dt>發布者</dt><dd>{{ group.repo.split('/')[0] || '無法取得' }} · {{ statusLabel(publisherLabels, group.featured.publisherKind) }}</dd></div>
            <div><dt>更新日期</dt><dd>{{ updated(group.featured.updated) }}</dd></div>
            <div><dt>下載次數</dt><dd>{{ group.featured.downloads == null ? '無法取得' : countFormat.format(group.featured.downloads) }}</dd></div>
            <div><dt>授權</dt><dd>{{ group.featured.license || '無法取得' }} · {{ statusLabel(commercialLabels, group.featured.commercial) }}</dd></div>
            <div><dt>架構</dt><dd>{{ group.featured.architecture === 'unknown' ? '未確認' : group.featured.architecture || '未確認' }} · {{ statusLabel(supportLabels, group.featured.support) }}</dd></div>
          </dl>

          <template v-for="({ offer, fit: rating }, index) in group.variants" :key="offer.key">
            <button v-if="index === 1" class="store-other" type="button" :aria-expanded="expanded.has(group.repo)" @click="toggleVariants(group.repo)">
              <ChevronDown aria-hidden="true" />{{ expanded.has(group.repo) ? '收合其他壓縮版本' : `其他壓縮版本（${group.variants.length - 1}）` }}
            </button>
            <div v-if="index === 0 || expanded.has(group.repo)" class="store-variant" :class="{ 'store-recommended': index === 0 }">
              <div class="store-variant-detail">
                <div class="store-variant-heading">
                  <strong>{{ offer.quant === 'unknown' ? '壓縮方式未確認' : offer.quant || '量化未確認' }}</strong>
                  <span>{{ offer.sizeBytes > 0 ? bytes(offer.sizeBytes) : '大小無法取得' }}</span>
                  <span v-if="index === 0 && rating.label !== '不建議'" class="store-recommended-label">推薦版本</span>
                  <span class="store-fit" :data-tone="fitTones[rating.label]">{{ rating.label }}</span>
                  <span v-if="installedPath(offer)" class="store-installed">已安裝</span>
                </div>
                <p>{{ rating.reason }}<span v-if="rating.shortfall > 0"> 預估還差 {{ bytes(rating.shortfall) }}。</span></p>
                <p v-if="!installedPath(offer) && !queued(offer) && downloadIssue(offer) && downloadIssue(offer) !== rating.reason" class="store-warning">{{ downloadIssue(offer) }}</p>
              </div>
              <div class="store-variant-action">
                <button v-if="installedPath(offer)" type="button" class="button primary" :disabled="!!openingChat || chats.busy" @click="startChat(installedPath(offer))"><MessageSquare aria-hidden="true" />開始聊天</button>
                <button v-else-if="queued(offer)" type="button" class="button" @click="showQueue">查看下載</button>
                <button v-else type="button" class="button" :disabled="!!downloadIssue(offer) || catalog.pending.has(offer.key)" @click="confirmDownload(offer)"><ArrowDownToLine aria-hidden="true" />下載</button>
              </div>
            </div>
          </template>
        </article>
      </div>
    </section>

    <dialog ref="dialog" class="store-confirm" aria-labelledby="store-confirm-title" @cancel="onDialogCancel">
      <form v-if="selected" @submit.prevent="download">
        <h2 id="store-confirm-title">確認下載模型</h2>
        <dl>
          <div><dt>名稱</dt><dd>{{ selected.title || selected.repo }} · {{ selected.quant === 'unknown' ? '壓縮方式未確認' : selected.quant || '量化未確認' }}</dd></div>
          <div><dt>來源</dt><dd>https://huggingface.co/{{ selected.repo }}（{{ statusLabel(publisherLabels, selected.publisherKind) }}）</dd></div>
          <div><dt>總大小</dt><dd>{{ bytes(selected.sizeBytes) }}{{ selected.parts.length > 1 ? ` · ${selected.parts.length} 個分片` : '' }}</dd></div>
          <div><dt>目的地</dt><dd>{{ selected.destination }}</dd></div>
          <div><dt>授權</dt><dd>{{ selected.license || '無法取得' }}</dd></div>
          <div><dt>引擎支援</dt><dd>{{ statusLabel(supportLabels, selected.support) }}</dd></div>
          <div><dt>商用</dt><dd>{{ statusLabel(commercialLabels, selected.commercial) }}</dd></div>
        </dl>
        <p v-if="dialogError || selectedIssue" class="store-warning" role="alert">{{ dialogError || selectedIssue }}</p>
        <div class="store-confirm-actions">
          <button type="button" class="button" autofocus :disabled="selectedPending" @click="dialog?.close()">返回</button>
          <button type="submit" class="button primary" :disabled="selectedPending || !!selectedIssue">{{ selectedPending ? '正在加入佇列…' : '確認下載' }}</button>
        </div>
      </form>
    </dialog>

    <dialog ref="cleanupDialog" class="store-confirm" aria-labelledby="store-cleanup-title" @cancel="cleanupPending && $event.preventDefault()">
      <div v-if="cleanupSelection" class="store-cleanup-body">
        <h2 id="store-cleanup-title">{{ cleanupSelection.mode === 'clear' ? '清除未完成的檔案' : '取消下載' }}</h2>
        <p v-if="cleanupTask" class="store-cleanup-model">{{ cleanupTask.title }} · {{ cleanupTask.quant }}</p>
        <p v-if="cleanupSelection.mode === 'cancel'">保留進度後，下次下載同一版本時可接著下載。</p>
        <p v-else-if="cleanupTask && canClearDownload(cleanupTask)">將清除 {{ bytes(cleanupTask.retainedBytes) }} 的未完成片段。</p>
        <p>清理只處理模型商店確認可清除的未安裝片段。已安裝的模型會保留。</p>
        <p v-if="cleanupDialogError || (!cleanupPending && cleanupIssue)" class="store-warning" role="alert">{{ cleanupDialogError || cleanupIssue }}</p>
        <p v-if="cleanupPending" role="status">正在處理下載…</p>
        <div class="store-confirm-actions">
          <button type="button" class="button" autofocus :disabled="cleanupPending" @click="cleanupDialog?.close()">返回</button>
          <template v-if="cleanupSelection.mode === 'cancel'">
            <button type="button" class="button primary" :disabled="cleanupPending || !!cleanupIssue" @click="confirmCleanup('cancel')">保留進度</button>
            <button type="button" class="button store-destructive" :disabled="cleanupPending || !!cleanupIssue" @click="confirmCleanup('discard')">刪除未完成的檔案</button>
          </template>
          <button v-else type="button" class="button store-destructive" :disabled="cleanupPending || !!cleanupIssue" @click="confirmCleanup('clear')">確認清除</button>
        </div>
      </div>
    </dialog>
  </div>
</template>

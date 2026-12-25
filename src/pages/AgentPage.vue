<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { Bot, FolderOpen, Play, ShieldCheck } from 'lucide-vue-next'
import { type AgentMode, type AgentTask, maxAgentAttempts, useAgent, validAgentTimeout } from '../stores/agent'
import { useInference } from '../stores/inference'
import '../agent.css'

const agent = useAgent()
const inference = useInference()
const model = ref('')
const mode = ref<AgentMode>('read')
const command = ref('')
const timeoutSeconds = ref<number | ''>(30)
const prompt = ref('')
const selectedId = ref<string>()
const scanning = ref(false)
const modelError = ref('')
const undoDialog = ref<HTMLDialogElement>()
const undoRequest = ref<{ id: string; created: string[] }>()
const consented = ref(new Set<string>())
const undoError = ref('')
const models = computed(() => inference.library.models)
const tasks = computed(() => agent.status?.tasks ?? [])
const displayed = computed(() => tasks.value.find(task => task.id === selectedId.value) ?? agent.active ?? tasks.value[0])
const ready = computed(() => !!agent.status && !agent.statusError && !agent.pending)
const encoder = new TextEncoder()
const promptTooLong = computed(() => encoder.encode(prompt.value.trim()).length > 3200)
const canStart = computed(() => ready.value && !agent.active && !!agent.status?.root && !!prompt.value.trim() && !promptTooLong.value
  && models.value.some(item => item.path === model.value)
  && (mode.value !== 'check' || (!!command.value.trim() && validAgentTimeout(timeoutSeconds.value))))
const modes = { read: '唯讀', edit: '允許提案', check: '執行檢查' }
const states: Record<AgentTask['state'], string> = {
  running: '執行中', paused: '已暫停', approval: '等待批准', cancelled: '已取消', done: '已完成', error: '失敗',
}
const proposals = computed(() => {
  const task = agent.active
  const pending = task?.pending
  return task?.state === 'approval' && pending?.key && !task.execution ? [{ id: task.id, pending, mode: task.mode }] : []
})
const executions = computed(() => {
  const task = agent.active
  if (task?.mode !== 'check' || task.state !== 'approval' || !task.execution?.key || task.pending) return []
  return [{ id: task.id, ...task.execution, attempts: task.attempts ?? 0, timeoutSeconds: task.timeoutSeconds }]
})

type DiffRow = { before?: number; after?: number; kind: 'same' | 'removed' | 'added'; text: string }
const diff = computed(() => {
  const proposal = proposals.value[0]?.pending
  const lines = (text: string | null | undefined) => text ? text.split('\n') : []
  const before = lines(proposal?.before), after = lines(proposal?.after)
  const rows: DiffRow[] = []
  const width = after.length + 1
  const coarse = (before.length + 1) * width > 250_000
  const matches = !coarse && before.length && after.length ? new Uint32Array((before.length + 1) * width) : undefined
  if (matches) {
    for (let i = before.length - 1; i >= 0; i--) {
      for (let j = after.length - 1; j >= 0; j--) {
        matches[i * width + j] = before[i] === after[j] ? 1 + matches[(i + 1) * width + j + 1]
          : Math.max(matches[(i + 1) * width + j], matches[i * width + j + 1])
      }
    }
  }
  let i = 0, j = 0
  while (i < before.length || j < after.length) {
    if (i < before.length && j < after.length && before[i] === after[j]) {
      rows.push({ before: i + 1, after: j + 1, kind: 'same', text: before[i++] }); j++
    } else if (i < before.length && (!matches || j === after.length || matches[(i + 1) * width + j] >= matches[i * width + j + 1])) {
      rows.push({ before: i + 1, kind: 'removed', text: before[i++] })
    } else {
      rows.push({ after: j + 1, kind: 'added', text: after[j++] })
    }
  }
  return { rows, coarse }
})

watch(models, entries => {
  if (!entries.some(item => item.path === model.value)) model.value = entries[0]?.path ?? ''
}, { immediate: true })
watch(() => displayed.value?.id, () => { undoError.value = '' })

async function scanModels() {
  scanning.value = true
  modelError.value = ''
  try { await inference.scan() }
  catch { modelError.value = '無法取得本機模型。' }
  finally { scanning.value = false }
}

onMounted(() => { agent.monitor(); void scanModels() })
onBeforeUnmount(agent.dispose)

async function start() {
  if (!canStart.value) return
  const id = await agent.begin(prompt.value, model.value, mode.value, command.value, Number(timeoutSeconds.value))
  if (id) selectedId.value = id
}

async function undo(id: string, confirmCreated: string[] = []) {
  undoError.value = ''
  await agent.control(id, 'undo', { confirmCreated })
  undoError.value = agent.error
  if (!undoError.value && agent.status?.tasks.find(task => task.id === id)?.restored) undoDialog.value?.close()
}

async function prepareUndo(task: AgentTask) {
  if (!ready.value || !agent.canUndo(task)) return
  if (!task.created?.length) { await undo(task.id); return }
  undoError.value = ''
  undoRequest.value = { id: task.id, created: [...task.created] }
  consented.value = new Set()
  await nextTick()
  undoDialog.value?.showModal()
}

function confirmUndo() {
  const request = undoRequest.value
  const task = tasks.value.find(task => task.id === request?.id)
  if (!request || !ready.value || !request.created.every(path => consented.value.has(path))) return
  if (!task || !agent.canUndo(task)) { undoError.value = '目前無法還原，請核對工作資料夾與任務狀態。'; return }
  void undo(request.id, request.created)
}

function modelName(path: string) {
  return models.value.find(item => item.path === path)?.name || path.split(/[\\/]/).at(-1) || '無法取得'
}
</script>

<template>
  <div class="agent-page">
    <div class="agent-heading">
      <Bot aria-hidden="true" />
      <h1>AI Agent</h1>
      <span class="agent-scope"><ShieldCheck aria-hidden="true" />本機工作區</span>
    </div>

    <form class="agent-panel agent-setup" @submit.prevent="start">
      <div class="agent-setup-row">
        <div class="agent-root">
          <button type="button" class="button" :disabled="!ready || !!agent.active" @click="agent.pick()"><FolderOpen aria-hidden="true" />選擇工作資料夾</button>
          <p v-if="agent.status?.root" class="agent-path">{{ agent.status.root }}</p>
          <p v-else>{{ agent.status ? '尚未選擇資料夾' : agent.statusError ? '無法取得工作資料夾' : '正在讀取工作資料夾…' }}</p>
        </div>
        <label class="agent-field">任務模型
          <select v-model="model" aria-label="任務模型" :disabled="!!agent.active || agent.pending || !models.length">
            <option v-if="!models.length" value="">{{ scanning ? '正在讀取模型…' : '無可用模型' }}</option>
            <option v-for="item in models" :key="item.path" :value="item.path">{{ item.name }}</option>
          </select>
        </label>
      </div>
      <label class="agent-field agent-mode">任務模式
        <select v-model="mode" aria-label="任務模式" :disabled="!!agent.active || agent.pending">
          <option value="read">唯讀</option><option value="edit">允許提案</option><option value="check">執行檢查</option>
        </select>
      </label>
      <p v-if="mode === 'edit'">可提出新增、修改或刪除檔案的建議，請先核對差異再批准。</p>
      <template v-if="mode === 'check'">
        <div class="agent-check-fields">
          <label class="agent-field">檢查指令
            <input v-model="command" aria-label="檢查指令" list="agent-check-examples" placeholder="例如 npm test" :disabled="!!agent.active || agent.pending" />
          </label>
          <label class="agent-field">逾時（秒）
            <input v-model.number="timeoutSeconds" type="number" aria-label="逾時秒數" min="3" max="120" step="1" :disabled="!!agent.active || agent.pending" />
          </label>
        </div>
        <datalist id="agent-check-examples">
          <option value="python report.py" /><option value="powershell check.ps1" /><option value="python -m unittest" /><option value="npm test" /><option value="cargo test" />
        </datalist>
        <p v-if="!validAgentTimeout(timeoutSeconds)" class="agent-error" role="status">逾時須為 3 至 120 秒間的整數。</p>
        <p v-else>每次執行前都須批准。檢查失敗時，Agent 可提出一筆修正後再請求執行。</p>
      </template>
      <p v-if="modelError" class="agent-error" role="alert">{{ modelError }} <button type="button" class="button" @click="scanModels">重新掃描</button></p>
      <p v-else-if="!scanning && !models.length">請先至「<RouterLink to="/models">已安裝模型</RouterLink>」匯入模型。</p>
      <label class="agent-field">任務說明
        <textarea v-model="prompt" aria-label="任務說明" rows="2" placeholder="例如：找出說明文件中的退貨期限，附上檔名與行號。" />
      </label>
      <p v-if="promptTooLong" class="agent-error" role="status">任務說明超過 3,200 位元組，請縮短文字。</p>
      <div class="agent-actions">
        <template v-if="agent.active">
          <span class="agent-state" :data-state="agent.active.state" role="status">{{ states[agent.active.state] }}</span>
          <button v-if="agent.active.mode !== 'check' && agent.active.state === 'running'" type="button" class="button" :disabled="!ready" @click="agent.control(agent.active.id, 'pause')">暫停</button>
          <button v-else-if="agent.active.mode !== 'check' && agent.active.state === 'paused'" type="button" class="button" :disabled="!ready" @click="agent.control(agent.active.id, 'resume')">繼續</button>
          <button type="button" class="button" :disabled="!ready" @click="agent.control(agent.active.id, 'cancel')">{{ agent.active.mode === 'check' && agent.active.state === 'running' ? '停止' : '取消' }}</button>
        </template>
        <button v-else type="submit" class="button primary" :disabled="!canStart"><Play aria-hidden="true" />開始任務</button>
      </div>
      <p v-if="agent.active?.allowWrites">這次任務已允許後續寫入，刪除仍須逐檔確認。</p>
      <p v-if="agent.statusError" class="agent-error" role="alert">{{ agent.statusError }}</p>
      <p v-if="agent.error && !proposals.length && !executions.length && !undoError" class="agent-error" role="alert">{{ agent.error }}</p>
    </form>

    <section v-for="execution in executions" :key="execution.key" class="agent-panel agent-proposal" aria-label="執行批准">
      <h2>{{ execution.attempts ? '核對重試指令' : '核對檢查指令' }}</h2>
      <dl class="agent-execution-data">
        <div><dt>完整指令</dt><dd><code>{{ execution.command }}</code></dd></div>
        <div><dt>工作目錄</dt><dd><code>{{ execution.cwd }}</code></dd></div>
        <div><dt>逾時</dt><dd>{{ validAgentTimeout(execution.timeoutSeconds) ? `${execution.timeoutSeconds} 秒` : '無法確認' }}</dd></div>
        <div><dt>執行次數</dt><dd>{{ execution.attempts < maxAgentAttempts ? `第 ${execution.attempts + 1} 次，最多 ${maxAgentAttempts} 次` : '已達執行上限' }}</dd></div>
      </dl>
      <p class="agent-execution-risk">指令未隔離，會以目前帳號的權限執行，可能讀寫工作區外的資料、連網或刪除檔案。指令造成的變更無法由任務還原。請只執行你信任的程式。</p>
      <p>本次批准只適用於上方指令的一次執行。批次寫入授權不包含執行指令或刪除檔案。</p>
      <p v-if="agent.error" class="agent-error" role="alert">{{ agent.error }}</p>
      <div class="agent-actions">
        <button type="button" class="button" :disabled="!ready" @click="agent.control(execution.id, 'reject', { key: execution.key })">拒絕</button>
        <button type="button" class="button primary" :disabled="!ready || !validAgentTimeout(execution.timeoutSeconds) || execution.attempts >= maxAgentAttempts" @click="agent.control(execution.id, 'execute', { key: execution.key })">批准執行</button>
      </div>
    </section>

    <section v-for="proposal in proposals" :key="proposal.pending.key" class="agent-panel agent-proposal" aria-label="修改提案">
      <h2>{{ proposal.pending.kind === 'delete' ? '刪除檔案' : proposal.pending.before === null ? '新增檔案' : '修改檔案' }}提案</h2>
      <code class="agent-proposal-path">{{ proposal.pending.path }}</code>
      <p>行號依序為修改前、修改後。− 代表移除，+ 代表新增。</p>
      <p v-if="diff.coarse">差異較大，以下完整列出無法逐行對齊的原文與新內容。</p>
      <div class="agent-diff" tabindex="0" role="region" aria-label="檔案逐行差異">
        <div v-for="(row, index) in diff.rows" :key="index" class="agent-diff-line" :data-kind="row.kind">
          <span>{{ row.before }}</span><span>{{ row.after }}</span><span aria-hidden="true">{{ row.kind === 'removed' ? '−' : row.kind === 'added' ? '+' : ' ' }}</span><code>{{ row.text.replace(/\r$/, '␍') }}</code>
        </div>
        <p v-if="!diff.rows.length">沒有文字行。</p>
      </div>
      <p v-if="proposal.pending.kind === 'delete'">這次批准只適用於上方檔案的刪除。</p>
      <p v-else-if="proposal.mode === 'check'">這次批准只套用上方修正。再次執行檢查仍須另行批准。</p>
      <p v-else>可允許這次任務後續寫入。每次刪除檔案仍須另外確認。</p>
      <p v-if="agent.error" class="agent-error" role="alert">{{ agent.error }}</p>
      <div class="agent-actions">
        <button type="button" class="button" :disabled="!ready" @click="agent.control(proposal.id, 'reject', { key: proposal.pending.key })">拒絕</button>
        <button v-if="proposal.pending.kind === 'write' && proposal.mode !== 'check'" type="button" class="button" :disabled="!ready" @click="agent.control(proposal.id, 'allowWrites', { key: proposal.pending.key })">本次任務允許寫入</button>
        <button type="button" class="button primary" :disabled="!ready" @click="agent.control(proposal.id, 'approve', { key: proposal.pending.key })">{{ proposal.pending.kind === 'delete' ? '批准刪除' : '批准寫入' }}</button>
      </div>
    </section>

    <div class="agent-work">
      <section class="agent-panel agent-detail" aria-label="任務詳情">
        <div v-if="displayed" class="agent-detail-heading">
          <h2>任務詳情</h2><span class="agent-state" :data-state="displayed.state">{{ states[displayed.state] }}</span>
        </div>
        <p v-if="displayed" class="agent-task-prompt">{{ displayed.prompt }}</p>
        <p v-if="displayed" class="agent-task-meta">{{ modelName(displayed.model) }} · {{ displayed.root }} · {{ modes[displayed.mode ?? 'read'] || '唯讀' }}</p>

        <h2>計畫</h2>
        <ol v-if="(displayed?.mode ?? mode) === 'check'" class="agent-plan"><li>核對指令與工作位置，等待批准</li><li>執行檢查並呈現結果</li><li>失敗時由本機模型提出修正，重試前再次確認</li></ol>
        <ol v-else class="agent-plan"><li>列出資料夾中的檔案</li><li>搜尋並讀取與任務相關的內容</li><li>{{ (displayed?.mode ?? mode) === 'edit' ? '由本機模型整理修改提案，等待批准' : '由本機模型整理回答與來源' }}</li></ol>
        <template v-if="displayed">
          <div v-if="(displayed.changes ?? 0) > 0 || displayed.restored" class="agent-restore">
            <p>{{ displayed.restored ? '已還原變更' : `已套用 ${displayed.changes} 筆變更` }}</p>
            <p v-if="!displayed.restored && agent.status?.root !== displayed.root">如要還原，請重新選擇此任務的工作資料夾。</p>
            <button v-if="agent.canUndo(displayed)" type="button" class="button" :disabled="!ready" @click="prepareUndo(displayed)">還原變更</button>
            <p v-if="undoError" class="agent-error" role="alert">{{ undoError }}</p>
          </div>
          <h2>執行步驟</h2>
          <ol v-if="displayed.steps.length" class="agent-steps"><li v-for="(step, index) in displayed.steps" :key="index">{{ step }}</li></ol>
          <p v-else>尚無步驟紀錄。</p>
          <p v-if="displayed.error" class="agent-error">{{ displayed.error }}</p>
          <template v-if="displayed.mode === 'check'">
            <h2>檢查輸出</h2>
            <p v-if="displayed.command" class="agent-task-meta"><code>{{ displayed.command }}</code></p>
            <p>已執行 {{ displayed.attempts ?? 0 }} / {{ maxAgentAttempts }} 次<span v-if="displayed.exitCode != null"> · 結束代碼 {{ displayed.exitCode }}</span></p>
            <p v-if="displayed.state === 'approval' && displayed.execution && displayed.attempts">重試等待批准。</p>
            <p v-else-if="displayed.state === 'approval' && displayed.pending">已提出修正，等待核對差異。</p>
            <pre v-if="displayed.output" class="agent-check-output" tabindex="0" aria-label="檢查輸出">{{ displayed.output }}</pre>
            <p v-else>尚無檢查輸出。</p>
          </template>
          <h2>回答</h2>
          <p v-if="displayed.answer" class="agent-answer">{{ displayed.answer }}</p>
          <p v-else>尚無回答。</p>
          <h2>來源</h2>
          <ul v-if="displayed.sources.length" class="agent-sources"><li v-for="(source, index) in displayed.sources" :key="index">{{ source }}</li></ul>
          <p v-else>沒有來源紀錄。</p>
        </template>
      </section>

      <section class="agent-panel agent-history" aria-labelledby="agent-history-title">
        <h2 id="agent-history-title">任務歷史</h2>
        <ul v-if="tasks.length">
          <li v-for="task in tasks" :key="task.id">
            <button type="button" :aria-pressed="displayed?.id === task.id" @click="selectedId = task.id">
              <strong>{{ task.prompt }}</strong><span>{{ states[task.state] }}</span>
            </button>
          </li>
        </ul>
        <p v-else>{{ agent.status ? '沒有任務紀錄。' : agent.statusError ? '無法取得任務歷史。' : '正在讀取任務歷史…' }}</p>
      </section>
    </div>

    <dialog ref="undoDialog" class="agent-undo-dialog" aria-labelledby="agent-undo-heading" @cancel="agent.pending && $event.preventDefault()">
      <div v-if="undoRequest" class="agent-undo-content">
        <h2 id="agent-undo-heading">確認還原與移除新增檔案</h2>
        <p>還原將移除下列新建檔案，請逐一確認。</p>
        <ul class="agent-undo-paths"><li v-for="path in undoRequest.created" :key="path">
          <label><input v-model="consented" type="checkbox" :value="path" :disabled="agent.pending" /> <span>同意移除 <code>{{ path }}</code></span></label>
        </li></ul>
        <p v-if="undoError" class="agent-error" role="alert">{{ undoError }}</p>
        <div class="agent-actions">
          <button type="button" class="button" autofocus :disabled="agent.pending" @click="undoDialog?.close()">返回</button>
          <button type="button" class="button primary" :disabled="!ready || !undoRequest.created.every(path => consented.has(path))" @click="confirmUndo">確認還原</button>
        </div>
      </div>
    </dialog>
  </div>
</template>

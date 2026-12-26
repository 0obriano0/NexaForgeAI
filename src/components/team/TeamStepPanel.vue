<script setup lang="ts">
import { computed, nextTick, ref, watch } from 'vue'
import MediaPreview from '../creative/MediaPreview.vue'
import { useChats } from '../../stores/chats'
import { type CreativeJob, useCreative } from '../../stores/creative'
import { stepStates, teamBoardFields, teamBoardFingerprint, teamKinds, type Team, type TeamStep, useTeam } from '../../stores/team'

const props = defineProps<{ team: Team; step: TeamStep }>()
const store = useTeam()
const chats = useChats()
const creative = useCreative()
const instruction = ref(''), model = ref(''), reviewText = ref(''), choice = ref('')
const visibleMedia = ref(new Set<string>())
const mediaDialog = ref<HTMLDialogElement>()
const fullMedia = ref<CreativeJob>()
const review = computed(() => props.team.status === 'review' && props.step.status === 'review')
const question = computed(() => props.team.status === 'question' && props.step.status === 'question')
const waiting = computed(() => props.step.status === 'waiting')
const textKind = computed(() => ['text', 'bible', 'board'].includes(props.step.kind))
const media = computed(() => props.step.assets.map(id => ({ id, job: creative.status?.jobs.find(job => job.id === id && job.status === 'done') })))
const disabled = computed(() => store.pending || !!store.statusError)
const canRetry = computed(() => ['failed', 'done', 'review'].includes(props.step.status) && (props.team.status !== 'running' || props.step.status === 'failed'))
const bibleFields = ['人物', '物件', '場景', '風格', '人物提示詞', '物件提示詞']
const plotLabels = { covered: '已涵蓋', missing: '缺漏', crowded: '擁擠', conflict: '不符', uncertain: '待確認' }
const answer = ref('')
const checking = ref(false)
const reselectId = ref('')
const showPlot = computed(() => props.step.kind === 'board' && (review.value || (props.step.status === 'done' && !!props.step.plot)))
const plotChanged = computed(() => {
  const draft = teamBoardFingerprint(reviewText.value)
  if (!props.step.plot) return review.value && reviewText.value !== props.step.output && draft !== teamBoardFingerprint(props.step.output)
  return draft === undefined || draft !== teamBoardFingerprint(props.step.plot.board)
})
const canReselect = computed(() => props.team.mode === 'story' && props.step.kind === 'shot' && props.step.status === 'done'
  && props.team.status !== 'running' && props.step.assets.length >= 2 && props.step.assets.includes(props.step.choice))

const structured = computed(() => {
  if (!['bible', 'board'].includes(props.step.kind)) return
  try {
    const json: unknown = JSON.parse(reviewText.value.trim().replace(/^\x60\x60\x60(?:json)?\s*([\s\S]*?)\s*\x60\x60\x60$/i, '$1'))
    const fields = props.step.kind === 'bible' ? bibleFields : teamBoardFields
    const rows: unknown[] = props.step.kind === 'bible' ? [json] : Array.isArray(json) ? json : []
    if (rows.length !== (props.step.kind === 'bible' ? 1 : 4)) return
    const result = rows.map(row => {
      if (!row || typeof row !== 'object' || Array.isArray(row)) return
      const record = row as Record<string, unknown>
      if (!fields.every(field => typeof record[field] === 'string')) return
      return Object.fromEntries(fields.map(field => [field, record[field] as string]))
    })
    if (result.every(row => row !== undefined)) return { fields, rows: result }
  } catch { /* Raw text can be repaired using the editor. */ }
})
const canApprove = computed(() => {
  if (!textKind.value) return !!choice.value && props.step.assets.includes(choice.value)
  if (props.step.kind === 'text') return !!reviewText.value.trim()
  return !!structured.value?.rows.every(row => Object.values(row).every(value => value.trim()))
})
const canCheck = computed(() => review.value && props.step.kind === 'board' && !!structured.value && !disabled.value && !checking.value)

watch([() => props.step.id, () => props.step.choice, canReselect], () => { reselectId.value = '' })
watch(() => props.step.id, () => { answer.value = ''; visibleMedia.value.clear() }, { immediate: true })
watch([() => props.step.id, () => props.step.instruction, () => props.step.model], () => {
  instruction.value = props.step.instruction
  model.value = props.step.model
}, { immediate: true })
watch([() => props.step.id, () => props.step.output, () => props.step.attempts, () => props.step.status], () => {
  reviewText.value = props.step.kind === 'board' && props.step.status === 'review'
    ? store.boardDrafts.get(props.step.id) ?? props.step.output : props.step.output
  choice.value = props.step.assets.includes(props.step.choice) ? props.step.choice : props.step.assets.length === 1 ? props.step.assets[0] : ''
}, { immediate: true })

function setReviewText(value: string) {
  reviewText.value = value
  if (props.step.kind === 'board') store.boardDrafts.set(props.step.id, value)
}

function changeField(index: number, field: string, event: Event) {
  if (!structured.value) return
  const rows = structured.value.rows.map(row => ({ ...row }))
  rows[index][field] = (event.target as HTMLTextAreaElement).value
  setReviewText(JSON.stringify(props.step.kind === 'bible' ? rows[0] : rows, null, 2))
}

async function checkPlot() {
  const draft = structured.value
  if (!canCheck.value || !draft) return
  checking.value = true
  const value = JSON.stringify(draft.rows)
  store.boardDrafts.set(props.step.id, reviewText.value)
  try { await store.action({ id: props.team.id, action: 'check', step: props.step.id, value }) }
  finally { checking.value = false }
}

async function confirmReselect() {
  const candidate = reselectId.value
  if (!canReselect.value || disabled.value || candidate === props.step.choice || !props.step.assets.includes(candidate)) return
  if (await store.action({ id: props.team.id, action: 'reselect', step: props.step.id, choice: candidate })) reselectId.value = ''
}

async function enlarge(job: CreativeJob) {
  fullMedia.value = job
  await nextTick()
  if (fullMedia.value?.id === job.id && !mediaDialog.value?.open) mediaDialog.value?.showModal()
}

function approve() {
  if (!review.value || !canApprove.value || disabled.value) return
  const rows = structured.value?.rows
  void store.action({ id: props.team.id, action: 'approve', step: props.step.id,
    ...(textKind.value ? { value: rows ? JSON.stringify(props.step.kind === 'bible' ? rows[0] : rows) : reviewText.value } : { choice: choice.value }),
  })
}

function revise(action: 'edit' | 'retry') {
  if (disabled.value || (action === 'edit' ? !waiting.value : !canRetry.value)) return
  void store.action({ id: props.team.id, action, step: props.step.id,
    ...(instruction.value !== props.step.instruction ? { value: instruction.value } : {}),
    ...(textKind.value && model.value && model.value !== props.step.model ? { model: model.value } : {}),
  })
}

async function submitAnswer() {
  const text = answer.value.trim()
  if (!text || !question.value || disabled.value) return
  if (await store.action({ id: props.team.id, action: 'answer', step: props.step.id, value: text })) answer.value = ''
}
</script>

<template>
  <article class="team-panel team-step" data-testid="team-step-detail" :data-step-id="step.id" :data-step-kind="step.kind">
    <div class="team-heading"><h2>{{ step.title }}</h2><span class="team-state" :data-state="step.status">{{ stepStates[step.status] }}</span></div>
    <p>{{ teamKinds[step.kind] ?? step.kind }} · {{ textKind ? chats.modelName(step.model) : step.model }}<template v-if="step.attempts"> · 已嘗試 {{ step.attempts }} 次</template></p>
    <p v-if="step.error" class="team-error" role="alert">{{ step.error }}</p>
    <details v-if="step.input" class="team-disclosure"><summary>收到的資料與交接</summary><pre data-testid="team-step-input">{{ step.input }}</pre></details>

    <section v-if="showPlot" class="team-plot" aria-label="情節核對" data-testid="team-plot">
      <h3>情節核對</h3>
      <p>核對報告供參考。請核對情節與分鏡，再自行確認是否繼續。</p>
      <p v-if="plotChanged" class="team-plot-warning" role="status">目前分鏡已改動，尚未重新核對。</p>
      <p v-if="step.plot?.error" class="team-error" role="alert">{{ step.plot.error }}</p>
      <div v-if="step.plot?.items.length" class="team-plot-scroll">
        <table aria-label="情節核對逐條結果"><colgroup><col class="team-plot-event" /><col class="team-plot-state" /><col /></colgroup>
          <thead><tr><th scope="col">情節</th><th scope="col">狀態與鏡次</th><th scope="col">理由</th></tr></thead>
          <tbody><tr v-for="(item, index) in step.plot.items" :key="index">
            <th scope="row">{{ item.event }}</th>
            <td><strong :data-plot-state="item.status">{{ plotLabels[item.status] }}</strong><small>{{ item.shots.length ? item.shots.map(shot => `第 ${shot} 鏡`).join('、') : '無對應鏡次' }}</small></td>
            <td>{{ item.note || '未提供理由' }}</td>
          </tr></tbody>
        </table>
      </div>
      <p v-else-if="!step.plot?.error">尚無情節核對結果。</p>
      <div v-if="review" class="team-actions">
        <button type="button" class="button" data-testid="team-plot-check" :disabled="!canCheck" @click="checkPlot">{{ checking ? '正在核對…' : '重新核對' }}</button>
        <button type="button" class="button" data-testid="team-board-rewrite" :disabled="disabled || !canRetry" @click="revise('retry')">重寫分鏡</button>
      </div>
    </section>

    <template v-if="question">
      <h3>補充工作所需資料</h3>
      <pre v-if="step.output">{{ step.output }}</pre>
      <label class="team-form">補充說明<textarea v-model="answer" rows="3" data-testid="team-step-answer" /></label>
      <div class="team-actions"><button type="button" class="button primary" data-testid="team-step-answer-submit" :disabled="disabled || !answer.trim()" @click="submitAnswer">送出補充</button></div>
    </template>

    <template v-else-if="review && textKind">
      <h3>核對並修改成果</h3>
      <div v-if="structured" class="team-structured" data-testid="team-structured-review">
        <fieldset v-for="(row, index) in structured.rows" :key="index" class="team-form"><legend v-if="step.kind === 'board'">第 {{ index + 1 }} 鏡</legend>
          <label v-for="field in structured.fields" :key="field">{{ field }}<textarea :value="row[field]" :data-testid="'team-review-field-' + index + '-' + field" rows="2" :disabled="disabled" @input="changeField(index, field, $event)" /></label>
        </fieldset>
      </div>
      <template v-else>
        <p v-if="step.kind !== 'text'" class="team-error">成果格式不完整。可修正 JSON，或重新執行這件工作。</p>
        <label class="team-form">交付文字<textarea :value="reviewText" data-testid="team-review-text" rows="6" :disabled="disabled" @input="setReviewText(($event.target as HTMLTextAreaElement).value)" /></label>
      </template>
      <details class="team-disclosure"><summary>查看原始輸出</summary><pre>{{ step.output }}</pre></details>
    </template>
    <template v-else-if="step.output">
      <h3>工作成果</h3><pre data-testid="team-step-output">{{ step.output }}</pre>
    </template>

    <div v-if="media.length" class="team-assets" data-testid="team-assets">
      <div v-for="(asset, index) in media" :key="asset.id" class="team-asset" :data-asset-id="asset.id">
        <label v-if="review && !textKind" class="team-check"><input v-model="choice" type="radio" :name="'team-choice-' + step.id" :value="asset.id" data-testid="team-asset-choice" :disabled="disabled" />選擇作品 {{ index + 1 }}</label>
        <p v-else>作品 {{ index + 1 }}<span v-if="asset.id === step.choice"> · 已選定</span></p>
        <MediaPreview v-if="asset.job && ((review && ['reference', 'shot', 'image'].includes(step.kind)) || visibleMedia.has(asset.id))" :job="asset.job" />
        <button v-else-if="asset.job" type="button" class="button" data-testid="team-asset-preview" @click="visibleMedia.add(asset.id)">預覽作品</button>
        <p v-else>正在取得作品，若未出現請至作品歷史核對。</p>
        <button v-if="asset.job" type="button" class="button" data-testid="team-asset-enlarge" @click="enlarge(asset.job)">放大預覽</button>
        <button v-if="canReselect && asset.id !== step.choice" type="button" class="button" data-testid="team-change-choice" :aria-pressed="reselectId === asset.id" :disabled="disabled" @click="reselectId = asset.id">改用這張圖</button>
      </div>
    </div>
    <div v-if="canReselect && reselectId" class="team-plot" aria-label="確認換圖">
      <p>改用作品 {{ step.assets.indexOf(reselectId) + 1 }} 只會讓這一鏡的影片與接片需要重做。確認後會開始重做相依影片。</p>
      <div class="team-actions"><button type="button" class="button" :disabled="disabled" @click="reselectId = ''">返回</button><button type="button" class="button primary" data-testid="team-change-choice-confirm" :disabled="disabled" @click="confirmReselect">確認改圖並重做</button></div>
    </div>
    <div v-if="review" class="team-actions"><button type="button" class="button primary" data-testid="team-step-approve" :disabled="disabled || !canApprove" @click="approve">{{ step.kind === 'board' ? '確認並繼續' : textKind ? '核准成果' : '核准選定作品' }}</button></div>

    <details class="team-disclosure" :open="waiting">
      <summary>{{ waiting ? '調整執行指示' : '執行指示與重做' }}</summary>
      <div class="team-form">
        <label>工作指示<textarea v-model="instruction" data-testid="team-step-instruction" rows="4" :disabled="(!waiting && !canRetry) || disabled" /></label>
        <label v-if="textKind">工作模型<select v-model="model" data-testid="team-step-model" :disabled="(!waiting && !canRetry) || disabled"><option v-if="model && !chats.models.some(item => item.path === model)" :value="model">{{ chats.modelName(model) }}</option><option v-for="item in chats.models" :key="item.path" :value="item.path">{{ item.name }}</option></select></label>
        <p v-else-if="step.model">媒體模型 {{ step.model }}</p>
        <div class="team-actions">
          <button v-if="waiting" type="button" class="button" data-testid="team-step-edit" :disabled="disabled" @click="revise('edit')">儲存指示</button>
          <button v-if="canRetry" type="button" class="button" data-testid="team-step-retry" :disabled="disabled" @click="revise('retry')">重做這件工作</button>
        </div>
        <p v-if="canRetry">重做會保留本次歷史，依賴這件工作的後續成果可能需要重做。</p>
      </div>
    </details>
    <details v-if="step.history.length" class="team-disclosure" data-testid="team-step-history"><summary>歷次成果（{{ step.history.length }}）</summary><ol class="team-compact-list"><li v-for="(item, index) in step.history" :key="index"><pre>{{ item }}</pre></li></ol></details>
    <dialog ref="mediaDialog" class="team-dialog team-media-dialog" aria-label="作品放大預覽" @close="fullMedia = undefined">
      <div v-if="fullMedia" class="team-panel">
        <div class="team-heading"><h2>作品預覽</h2><button type="button" class="button" autofocus @click="mediaDialog?.close()">關閉</button></div>
        <MediaPreview :job="fullMedia" />
      </div>
    </dialog>
  </article>
</template>

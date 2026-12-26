<script setup lang="ts">
import { computed, onMounted, ref, watch } from 'vue'
import TeamStepPanel from './TeamStepPanel.vue'
import { useChats } from '../../stores/chats'
import { useCreative } from '../../stores/creative'
import { stepStates, teamKinds, teamStates, type Team, useTeam } from '../../stores/team'

const props = defineProps<{ team: Team; stepId?: number }>()
const store = useTeam()
const chats = useChats()
const creative = useCreative()
const running = computed(() => props.team.steps.find(step => step.status === 'running'))
const requiringInput = computed(() => props.team.steps.find(step => step.status === 'review' || step.status === 'question'))
const focused = computed(() => props.stepId !== undefined ? props.team.steps.find(step => step.id === props.stepId)
  : requiringInput.value ?? running.value ?? props.team.steps.find(step => step.status === 'failed')
    ?? (props.team.status === 'done' ? props.team.steps.at(-1) : undefined))
const addTitle = ref(''), addInstruction = ref(''), addModel = ref(''), addKind = ref('text'), answer = ref('')
const disabled = computed(() => store.pending || !!store.statusError || chats.busy || chats.loading)
const kinds = ['text', 'image', 'video', 'mesh', 'turntable', 'join']

watch(() => props.team.id, () => { addTitle.value = ''; addInstruction.value = ''; addKind.value = 'text'; answer.value = '' })
watch(() => chats.models, models => {
  if (!models.some(model => model.path === addModel.value)) addModel.value = models[0]?.path ?? ''
}, { immediate: true })
onMounted(creative.monitor)

async function add() {
  if (props.team.mode !== 'general' || props.team.status !== 'plan' || disabled.value || !addTitle.value.trim() || !addInstruction.value.trim()) return
  const value = JSON.stringify({ title: addTitle.value.trim(), kind: addKind.value, instruction: addInstruction.value.trim(), model: addKind.value === 'text' ? addModel.value : '' })
  if (await store.action({ id: props.team.id, action: 'add', value })) { addTitle.value = ''; addInstruction.value = '' }
}

async function submitAnswer() {
  if (disabled.value || !answer.value.trim()) return
  if (await store.action({ id: props.team.id, action: 'answer', value: answer.value.trim() })) answer.value = ''
}
</script>

<template>
  <div class="team-workspace" data-testid="team-workspace" :data-team-id="team.id">
    <div class="team-toolbar">
      <div class="team-heading"><h1>{{ team.title }}</h1><span class="team-state" :data-state="team.status">{{ teamStates[team.status] }}</span></div>
      <div class="team-actions">
        <button v-if="stepId !== undefined" type="button" class="button" data-testid="team-open-main" :disabled="chats.busy || chats.loading" @click="chats.open(team.id)">回到主聊天</button>
        <button v-if="team.status === 'running'" type="button" class="button" data-testid="team-pause" :disabled="disabled" @click="store.action({ id: team.id, action: 'pause' })">暫停</button>
        <button v-if="['paused', 'stopped'].includes(team.status)" type="button" class="button" data-testid="team-resume" :disabled="disabled" @click="store.action({ id: team.id, action: 'resume' })">繼續工作</button>
        <button v-if="['running','review','paused','question'].includes(team.status)" type="button" class="button" data-testid="team-stop" :disabled="disabled" @click="store.action({ id: team.id, action: 'stop' })">停止全部</button>
      </div>
    </div>
    <div class="team-scroll">
      <p v-if="store.statusError || store.error" class="team-error" role="alert">{{ store.statusError || store.error }}</p>
      <div class="team-panel team-summary" data-testid="team-summary">
        <p class="team-goal">{{ team.goal }}</p>
        <p>規劃 {{ chats.modelName(team.model) }}<template v-if="team.mode==='general'"> · 核查 {{ chats.modelName(team.reviewer) }}</template></p>
        <p v-if="running">正在工作 {{ running.title }} · {{ ['text','bible','board'].includes(running.kind) ? chats.modelName(running.model) : running.model }}</p>
        <p v-if="running && !['text','bible','board'].includes(running.kind)">前往創作工作室可查看目前佇列和生成進度。</p>
        <p v-if="team.message" data-testid="team-message" role="status">{{ team.message }}</p>
        <details v-if="(team.documents?.length ?? 0) || (team.inputs?.length ?? 0)" class="team-disclosure">
          <summary>起始資料（{{ team.documents?.length ?? 0 }} 份文件，{{ team.inputs?.length ?? 0 }} 件作品）</summary>
          <pre v-for="(document, index) in team.documents" :key="index">{{ document }}</pre>
          <ul v-if="team.inputs?.length" class="team-compact-list"><li v-for="id in team.inputs" :key="id">作品 {{ id }}</li></ul>
        </details>
      </div>

      <div v-if="team.status === 'question' && !requiringInput" class="team-panel team-form">
        <label>補充主聊天所需資料<textarea v-model="answer" rows="3" data-testid="team-answer" /></label>
        <div class="team-actions"><button type="button" class="button primary" data-testid="team-answer-submit" :disabled="disabled || !answer.trim()" @click="submitAnswer">送出補充</button></div>
      </div>

      <section v-if="stepId === undefined" class="team-panel" aria-label="分工計畫" data-testid="team-plan">
        <div class="team-heading"><h2>分工計畫</h2><button v-if="team.status === 'plan'" type="button" class="button primary" data-testid="team-approve-plan" :disabled="disabled || !team.steps.length" @click="store.action({ id: team.id, action: 'approve' })">同意計畫並開始</button></div>
        <p v-if="team.status==='plan'">每一步都會等你確認。點選工作可查看指示、調整模型或內容。</p>
        <p v-if="!team.steps.length">尚無分工項目。</p>
        <ol v-else class="team-plan-list">
          <li v-for="(step, index) in team.steps" :key="step.id">
            <button type="button" class="team-step-link" data-testid="team-step-open" :data-step-id="step.id" :data-step-kind="step.kind" :disabled="chats.busy || chats.loading" @click="chats.open(step.id)">
              <strong>{{ index + 1 }}. {{ step.title }}</strong><span class="team-state" :data-state="step.status">{{ stepStates[step.status] }}</span>
              <small>{{ teamKinds[step.kind] ?? step.kind }} · {{ ['text','bible','board'].includes(step.kind) ? chats.modelName(step.model) : step.model }}</small>
              <small v-if="team.status==='plan' && step.instruction">{{ step.instruction }}</small>
            </button>
          </li>
        </ol>
        <details v-if="team.mode === 'general' && team.status === 'plan'" class="team-disclosure">
          <summary>新增工作</summary>
          <form class="team-form" @submit.prevent="add">
            <div class="team-fields"><label>工作名稱<input v-model="addTitle" data-testid="team-add-title" /></label><label>類型<select v-model="addKind" data-testid="team-add-kind"><option v-for="kind in kinds" :key="kind" :value="kind">{{ teamKinds[kind] }}</option></select></label></div>
            <label>工作指示<textarea v-model="addInstruction" rows="3" data-testid="team-add-instruction" /></label>
            <label v-if="addKind === 'text'">聊天模型<select v-model="addModel" data-testid="team-add-model"><option v-for="model in chats.models" :key="model.path" :value="model.path">{{ model.name }}</option></select></label>
            <p v-else>媒體工作沿用上游作品。圖片和影片可在指示中使用 <code v-pre>{{文字成果}}</code>，帶入最近核准的文字。</p>
            <div class="team-actions"><button type="submit" class="button" data-testid="team-add-submit" :disabled="disabled || !addTitle.trim() || !addInstruction.trim() || (addKind === 'text' && !addModel)">加入計畫</button></div>
          </form>
        </details>
      </section>

      <TeamStepPanel v-if="focused" :key="focused.id" :team="team" :step="focused" />
    </div>
  </div>
</template>

<script setup lang="ts">
import { ArrowUpRight, ShieldCheck } from 'lucide-vue-next'
import { useChats } from '../stores/chats'
import { useTeam } from '../stores/team'
import { useRoute } from 'vue-router'
import { modes, creative } from '../navigation'
const chats=useChats()
const teams=useTeam()
const create = useRoute().path === '/create'
</script>

<template>
  <div class="launch" :class="{create}">
    <svg class="forge" viewBox="0 0 300 106" aria-hidden="true">
      <defs>
        <linearGradient id="edge" x1="0" x2=".8" y1="0" y2="1">
          <stop stop-color="#92edff"/><stop offset="1" stop-color="#4466fa"/>
        </linearGradient>
        <linearGradient id="fold" x1="0" x2="1" y1="0" y2="1">
          <stop stop-color="#e4e2ff"/><stop offset=".48" stop-color="#af97ff"/><stop offset="1" stop-color="#7051fc"/>
        </linearGradient>
      </defs>
      <g transform="rotate(-12,150,53)" fill="none" stroke="#7374ea">
        <ellipse cx="150" cy="53" rx="125" ry="35" opacity=".16"/>
        <ellipse cx="150" cy="53" rx="103" ry="28" opacity=".35" stroke-dasharray="2 5"/>
        <circle cx="25" cy="53" r="2" fill="#89b8ff"/><circle cx="242" cy="40" r="2.5" fill="#ae95ff"/>
      </g>
      <g transform="translate(110 13) scale(2.5)">
        <path fill="url(#edge)" d="M2 29V7L9 3V25Z"/><path fill="#7456fa" d="M23 7L30 3V25L23 29Z"/>
        <path fill="url(#fold)" d="M2 7L9 3L30 25L23 29Z"/>
      </g>
    </svg>
    <h1>{{ create ? '創作工作室' : '新對話' }}</h1>
    <p>{{ create ? '選擇創作工具' : '選擇對話類型' }}</p>
    <div class="options">
      <RouterLink v-for="item in create ? creative : modes" :key="item.path" :to="item.path" @click.capture="item.path==='/chat' && !chats.busy && ($event.preventDefault(),chats.newChat(null))"
        :style="{'--accent':item.color}" :aria-label="item.title">
        <div class="option-top"><component :is="item.icon"/><small v-if="item.path!=='/chat' && item.path!=='/agent'">開發中</small><small v-else class="available">可使用</small></div>
        <h2>{{ item.title }}<ArrowUpRight/></h2>
        <p>{{ item.note }}</p>
      </RouterLink>
    </div>
    <button v-if="!create" type="button" class="button team-launch" data-testid="team-create-open" :disabled="chats.busy || teams.pending" @click="teams.showCreator()">建立 AI 團隊</button>
    <p class="private"><ShieldCheck/>本機工作區 · 無須登入</p>
  </div>
</template>

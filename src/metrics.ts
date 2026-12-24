import type { Snapshot } from './api'
import { Cpu, Gpu, MemoryStick, Microchip } from 'lucide-vue-next'

type Value = number | null | undefined
export const unavailable = '無法取得'
export const fmt = (v: Value, n = 1) => v == null ? unavailable : v.toFixed(n)
export const gb = (v: Value) => v == null ? unavailable : fmt(v) + ' GiB'
export const pct = (v: Value) => v == null ? unavailable : fmt(v, 0) + '%'
export const used = (total: Value, free: Value) => total == null || free == null ? null : total - free
export function ratio(total: Value, free: Value) {
  const value = used(total, free)
  return value == null || !total ? null : value / total * 100
}
export const metrics = [
  { key:'cpu', label:'CPU', name:'處理器', color:'#9985ff', icon:Cpu, value:(s:Snapshot) => s.cpuUsage },
  { key:'gpu', label:'GPU', name:'顯示卡', color:'#5da6ff', icon:Gpu, value:(s:Snapshot) => s.gpuUsage },
  { key:'ram', label:'RAM', name:'記憶體', color:'#46d4c2', icon:MemoryStick, value:(s:Snapshot) => ratio(s.ramTotal,s.ramFree) },
  { key:'vram', label:'VRAM', name:'顯示記憶體', color:'#f7b675', icon:Microchip, value:(s:Snapshot) => ratio(s.vramTotal,s.vramFree) },
]
export const clock = (t:number) => new Date(t).toLocaleTimeString('zh-TW',{ hour12:false, hourCycle:'h23' })

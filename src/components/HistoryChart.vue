<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { init, use, graphic, type ECharts } from 'echarts/core'
import { LineChart } from 'echarts/charts'
import { CanvasRenderer } from 'echarts/renderers'
import { GridComponent, TooltipComponent } from 'echarts/components'
import { metrics, clock } from '../metrics'
import { useStudioStore } from '../stores/studio'

use([LineChart, GridComponent, TooltipComponent, CanvasRenderer])
const store = useStudioStore()
const el = ref<HTMLDivElement>()
const minutes = ref(1)
const enabled = ref(metrics.map(() => true))
let chart: ECharts | undefined
const observer = new ResizeObserver(() => chart?.resize())
function draw() {
  const last = store.history.at(-1)?.time
  if (!chart || !last) return
  const min = last - minutes.value * 60_000
  const rows = store.history.filter(x => x.time >= min)
  const axis = { color:'#9198ab', fontSize:11, margin:12, hideOverlap:true }
  chart.setOption({
    animation:false,
    grid:{ left:45, right:28, top:12, bottom:30 },
    tooltip:{trigger:'axis',backgroundColor:'#202431',borderColor:'#404456',textStyle:{color:'#eeeefa',fontSize:12},
      confine:true, valueFormatter:(v:number|null) => v == null ? '無法取得' : v.toFixed(1) + '%'},
    xAxis:{type:'time', min, max:last, splitNumber:5, axisLabel:{...axis,formatter:clock},
      axisTick:{show:false}, axisLine:{show:false}, axisPointer:{label:{formatter:(x:{value:number})=>clock(x.value)}}},
    yAxis:{type:'value',min:0,max:100,interval:25,axisLabel:{...axis,formatter:'{value}%'},splitLine:{lineStyle:{color:'#2c303c',type:'dashed'}}},
    series:metrics.map((m,i) => ({
      name:m.label, type:'line', symbol:'circle', symbolSize:5, showSymbol:rows.length === 1,
      lineStyle:{width:2},itemStyle:{color:m.color},
      areaStyle:{color:new graphic.LinearGradient(0,0,0,1,[{offset:0,color:m.color+'2b'},{offset:1,color:m.color+'00'}])},
      data:enabled.value[i] ? rows.map(x=>[x.time,m.value(x.data)]) : [],
    })),
  })
}
onMounted(() => {
  chart = init(el.value!)
  observer.observe(el.value!)
  draw()
})
watch([minutes, enabled, () => store.history], draw, { deep:true })
onBeforeUnmount(() => { observer.disconnect(); chart?.dispose() })
function toggle(i:number) {
  if (enabled.value[i] && enabled.value.filter(Boolean).length === 1) return
  enabled.value[i] = !enabled.value[i]
}
</script>
<template>
  <section class="panel trends">
    <div class="row"><h2>資源使用趨勢</h2>
      <div class="segment" role="group" aria-label="顯示期間">
        <button v-for="n in [1,3,5]" :key="n" :aria-pressed="minutes === n" @click="minutes = n">{{ n }} 分</button>
      </div>
    </div>
    <div class="legend">
      <button v-for="(m,i) in metrics" :key="m.key" :aria-pressed="enabled[i]"
        :disabled="enabled[i] && enabled.filter(Boolean).length === 1" @click="toggle(i)">
        <i :style="{background:m.color}"/>{{ m.label }}
      </button>
    </div>
    <div class="plot" ref="el" role="img" :aria-label="'過去 ' + minutes + ' 分鐘的硬體使用率'"></div>
    <p v-if="!store.history.length" class="waiting">{{ store.hardwareError ? '無法取得' : '正在收集第一筆資料…' }}</p>
  </section>
</template>

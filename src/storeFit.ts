import type { Snapshot } from './api'
import type { Offer } from './api/store'
import { budget, initial, reserve } from './chats'

type Label = '順暢' | '可以跑但較慢' | '不建議' | '未確認'
type Fit = { label: Label; reason: string; shortfall: number }

const GiB = 1024 ** 3
const ramReserve = 2

function result(label: Label, reason: string, shortfall = 0): Fit {
  return { label, reason, shortfall: Math.ceil(shortfall * GiB) }
}

function known(value: number | null | undefined): value is number {
  return value != null && Number.isFinite(value) && value >= 0
}

function insufficient(name: string, needed: number, total: number): Fit {
  return result('不建議', `預估${name}總容量不足，已計入安全餘量。`, needed - total)
}

function drive(path: string): string | undefined {
  // Match the Windows volume root, including extended-length drive paths.
  return path.replace(/^\\\\\?\\/, '').match(/^[a-z]:(?=[\\/]|$)/i)?.[0].toUpperCase()
}

function plans(offer: Offer) {
  const layers = offer.layers != null && Number.isSafeInteger(offer.layers) && offer.layers > 1 ? offer.layers : 1
  const lazyBytes = offer.lazyBytes > 0 && offer.lazyBytes < offer.sizeBytes ? offer.lazyBytes : 0
  const model = { ...offer, layers, lazyBytes }
  function estimate(offloaded: number) {
    const prefs = offloaded === 0 ? initial : offer.moe
      ? { ...initial, moeMode: 'manual' as const, cpuPercent: offloaded * 100 / layers }
      : { ...initial, hybrid: true, percent: 96 - offloaded }
    const load = budget(model, prefs)
    return {
      vram: load.vram + reserve,
      ram: load.ram + ramReserve + (model.lazyBytes ? 4 : 0),
    }
  }
  return { estimate, maxOffload: layers === 1 ? 0 : offer.moe ? layers : 95 }
}

function memoryFit(offer: Offer, hw: Snapshot, showUsage: boolean): Fit {
  const { estimate, maxOffload } = plans(offer)
  const { vramTotal, ramTotal, vramFree, ramFree } = hw
  const minimumRam = estimate(0).ram
  const minimumGpu = estimate(maxOffload).vram
  if (known(ramTotal) && ramTotal < minimumRam) {
    return insufficient('系統記憶體', minimumRam, ramTotal)
  }
  if (known(vramTotal) && vramTotal < minimumGpu) {
    if (offer.layers == null) {
      return result('未確認', '預估顯示記憶體總量不足以全 GPU 載入，無法取得模型層數來評估分載。')
    }
    return insufficient('顯示記憶體', minimumGpu, vramTotal)
  }
  if (!known(vramTotal) || !known(ramTotal)) {
    return result('未確認', '無法取得顯示記憶體或系統記憶體的總容量。')
  }

  // Find the least offloading that fits the GPU and therefore uses the least RAM.
  let first = 0
  let last = maxOffload
  while (first < last) {
    const mid = first + Math.floor((last - first) / 2)
    if (estimate(mid).vram <= vramTotal) last = mid
    else first = mid + 1
  }
  const load = estimate(first)
  if (load.ram > ramTotal) return insufficient('系統記憶體', load.ram, ramTotal)

  const label = first === 0 ? '順暢' : '可以跑但較慢'
  const occupied = [
    known(vramFree) && vramFree < load.vram ? '顯示記憶體' : '',
    known(ramFree) && ramFree < load.ram ? '系統記憶體' : '',
  ].filter(Boolean).join('和')
  if (showUsage && occupied) {
    const mode = first === 0 ? '順暢執行' : '分載執行，回覆可能較慢'
    return result(label, `目前可用的${occupied}不足，預估關閉其他程式後可${mode}。`)
  }
  const estimateReason = first === 0
    ? '預估可完全由 GPU 執行，系統記憶體也有安全餘量。'
    : offer.moe
      ? '預估需由 CPU 分擔部分 MoE 專家運算，回覆速度可能較慢。'
      : '預估需由 CPU 分擔部分模型運算，回覆速度可能較慢。'
  const liveUnknown = showUsage && (!known(vramFree) || !known(ramFree))
  return result(label, estimateReason + (liveUnknown ? '無法確認目前可用的記憶體容量。' : ''))
}

function assess(offer: Offer, hw: Snapshot | null | undefined, showUsage: boolean): Fit {
  if (offer.blocked) return result('不建議', offer.blocked)
  if (offer.support === 'unsupported') return result('不建議', '目前的對話引擎不支援這個模型。')
  if (hw?.cuda === false) return result('不建議', '這台電腦沒有可用的 CUDA GPU。')
  if (!hw) return result('未確認', '無法取得電腦的硬體資料。')
  if (!known(offer.sizeBytes) || offer.sizeBytes === 0) return result('未確認', '無法取得模型大小。')

  const destination = drive(offer.destination)
  const disk = destination && hw.disks.find(item => drive(item.drive) === destination)
  const size = offer.sizeBytes / GiB
  const diskNeeded = size + Math.max(1, size * 0.05)
  const diskTotal = disk ? disk.total : undefined
  if (!offer.installed && known(diskTotal) && diskTotal < diskNeeded) {
    return insufficient('儲存磁碟', diskNeeded, diskTotal)
  }
  const memory = hw.cuda === true
    ? memoryFit(offer, hw, showUsage)
    : result('未確認', '無法確認 CUDA GPU 是否可用。')
  if (memory.label === '不建議') return memory
  const rating = !offer.installed && !known(diskTotal)
    ? result('未確認', `${memory.reason}無法取得儲存磁碟的總容量。`)
    : memory
  if (offer.support !== 'supported') rating.reason = `引擎支援未確認。${rating.reason}`
  if (!offer.installed && showUsage && disk) {
    if (!known(disk.free)) rating.reason += '無法取得儲存磁碟目前可用的空間。'
    else if (disk.free < diskNeeded) {
      rating.reason += '儲存磁碟目前可用空間不足，請先釋放空間。'
      rating.shortfall = Math.ceil((diskNeeded - disk.free) * GiB)
    }
  }
  return rating
}

export function fit(offer: Offer, hw: Snapshot | null | undefined): Fit {
  const rating = assess(offer, hw, true)
  const score = quality(offer.quant)
  if (score > 0 && score < 4 && rating.label !== '不建議') {
    rating.reason += '此版本壓縮程度較高，回答品質可能下降。'
  }
  return rating
}

const labels: Record<Label, number> = { 順暢: 3, '可以跑但較慢': 2, 未確認: 1, 不建議: 0 }
const preferredQuality = 4.25 // Q4_K_M

function quality(quant: string): number {
  const name = quant.trim().toUpperCase()
  if (name === 'F32') return 32
  if (name === 'F16' || name === 'BF16') return 16
  if (name === 'MXFP4' || name === 'NVFP4') return 4.5
  const match = /^(I?Q)([1-8])(?:_|$)/.exec(name)
  if (!match) return 0
  const variant = /_L$/.test(name) ? 0.3 : /_M$/.test(name) ? 0.2 : /_S$/.test(name) ? 0.1 : 0
  return Number(match[2]) + variant + (match[1] === 'Q' ? 0.05 : 0)
}

export function recommend(offers: Offer[], hw: Snapshot | null | undefined): Offer {
  const total = hw?.vramTotal
  const gpuBudget = known(total) ? total - Math.max(reserve, total * 0.375) : 0
  const ranked = offers.map(offer => {
    const rating = assess(offer, hw, false)
    const score = quality(offer.quant)
    const preferred = labels[rating.label] >= 2 && score >= 4
    // The load estimate already includes the hardware reserve. Replace it for ranking only.
    const fitsReservedGpu = preferred && rating.label === '順暢'
      && plans(offer).estimate(0).vram - reserve <= gpuBudget
    return { offer, rating, score, preferred, fitsReservedGpu }
  })
  ranked.sort((a, b) => {
    const bothLower = !a.preferred && !b.preferred && labels[a.rating.label] >= 2 && labels[b.rating.label] >= 2
    const tier = Number(b.preferred) - Number(a.preferred)
      || Number(b.fitsReservedGpu) - Number(a.fitsReservedGpu)
      || (bothLower ? b.score - a.score : 0)
      || labels[b.rating.label] - labels[a.rating.label]
    if (tier) return tier
    if (a.rating.label === '不建議') {
      const unavailable = (offer: Offer) => Number(!!offer.blocked || offer.support === 'unsupported')
      return unavailable(a.offer) - unavailable(b.offer)
        || a.rating.shortfall - b.rating.shortfall
        || a.offer.sizeBytes - b.offer.sizeBytes
    }
    if (a.rating.label === '未確認') {
      const distance = (score: number) => Math.abs(score - preferredQuality)
      return Number(b.offer.support === 'supported') - Number(a.offer.support === 'supported')
        || distance(a.score) - distance(b.score)
        || a.offer.sizeBytes - b.offer.sizeBytes
    }
    return Number(b.offer.support === 'supported') - Number(a.offer.support === 'supported')
      || b.score - a.score
      || Number(!!b.offer.installed) - Number(!!a.offer.installed)
      || a.offer.sizeBytes - b.offer.sizeBytes
  })
  return ranked[0].offer
}

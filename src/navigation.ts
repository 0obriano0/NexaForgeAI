import {
  LayoutDashboard, MessagesSquare, Bot, SquareTerminal, Image, Film, AudioLines,
  LibraryBig, Store, Boxes, Cpu, Workflow, ListChecks, Activity, Puzzle, Settings2,
} from 'lucide-vue-next'

export const navigation = [
  { title: '首頁總覽', path: '/', icon: LayoutDashboard },
  { title: 'AI 對話', path: '/chat', icon: MessagesSquare },
  { title: 'AI Agent', path: '/agent', icon: Bot },
  { title: '程式工作室', path: '/code', icon: SquareTerminal },
  { title: '圖片生成', path: '/images', icon: Image },
  { title: '影片生成', path: '/videos', icon: Film },
  { title: '語音工作室', path: '/voice', icon: AudioLines },
  { title: '私人知識庫', path: '/knowledge', icon: LibraryBig },
  { title: '模型商店', path: '/store', icon: Store },
  { title: '已安裝模型', path: '/models', icon: Boxes },
  { title: '推理引擎', path: '/engines', icon: Cpu },
  { title: '工作流程', path: '/workflow', icon: Workflow },
  { title: '任務管理', path: '/tasks', icon: ListChecks },
  { title: '硬體監控', path: '/hardware', icon: Activity },
  { title: '外掛中心', path: '/plugins', icon: Puzzle },
  { title: '系統設定', path: '/settings', icon: Settings2 },
]

import {
  SquarePen, Search, Shapes, MessagesSquare, Bot, SquareTerminal, Image, Film, AudioLines,
  LibraryBig, Store, Boxes, Cpu, Workflow, ListChecks, Activity, Puzzle, Settings2, FolderOpen,
} from 'lucide-vue-next'

export const primary = [
  { title:'新對話', path:'/', icon:SquarePen },
  { title:'搜尋', path:'/search', icon:Search },
  { title:'創作工作室', path:'/create', icon:Shapes },
  { title:'知識庫', path:'/knowledge', icon:LibraryBig },
]
export const modes = [
  { title:'AI 對話', path:'/chat', icon:MessagesSquare, note:'問問題、整理想法與撰寫內容', color:'#aa99ff' },
  { title:'AI Agent', path:'/agent', icon:Bot, note:'搜尋工作資料夾，以本機模型回答並附來源', color:'#70b6ff' },
  { title:'程式工作室', path:'/code', icon:SquareTerminal, note:'閱讀、撰寫與檢查程式碼', color:'#60d9c0' },
]
export const creativeWorkspacePaths = ['/create', '/images', '/videos']
export const creative = [
  { title:'圖片生成', path:'/images', icon:Image, note:'從文字或參考圖開始', color:'#aa99ff' },
  { title:'影片生成', path:'/videos', icon:Film, note:'將想法轉成動態畫面', color:'#70b6ff' },
  { title:'語音工作室', path:'/voice', icon:AudioLines, note:'語音轉錄與合成', color:'#60d9c0' },
  { title:'工作流程', path:'/workflow', icon:Workflow, note:'串接多個創作步驟', color:'#ffbc80' },
]
export const groups = [
  { label:'一般', items:[
    { title:'一般設定', path:'/settings', icon:Settings2 },
    { title:'儲存位置', path:'/storage', icon:FolderOpen },
  ] },
  { label:'模型與引擎', items:[
    { title:'已安裝模型', path:'/models', icon:Boxes },
    { title:'模型商店', path:'/store', icon:Store },
    { title:'推理引擎', path:'/engines', icon:Cpu },
  ] },
  { label:'系統', items:[
    { title:'硬體監控', path:'/hardware', icon:Activity },
    { title:'外掛中心', path:'/plugins', icon:Puzzle },
  ] },
]
export const management = groups.flatMap(g => g.items)
export const navigation = [...primary, ...modes, ...creative, ...management,
  { title:'任務管理', path:'/tasks', icon:ListChecks },
]

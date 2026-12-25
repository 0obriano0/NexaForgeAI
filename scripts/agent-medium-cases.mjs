// v0.5.1 fixed before implementation. Inputs and acceptance rules. No model access.
const lines=(n,fn)=>Array.from({length:n},(_,i)=>fn(i+1))
const pad=n=>String(n).padStart(3,'0')
const actions=[
 [3,'葉雨晴','2027-05-04','確認場租'],[207,'李文豪','2027-05-12','核對車次'],
 [410,'徐安平','2027-05-18','寄送邀請函'],[621,'潘曉雲','2027-05-26','提交結案報告']]
const notes=lines(628,i=>{
 const action=actions.find(a=>a[0]===i)
 return action?'待辦：'+action.slice(1).join('，')+'。':
 '第'+pad(i)+'筆：'+['春季展場','交通安排','來賓接待','器材保管'][i%4]+'的歷次討論紀錄已經核對，本段記載既有流程及背景，無需另行安排。'
}).join('\n')+'\n'
const changes=[[7,107,91],[116,216,88],[239,339,428]]
const csv=changed=>['sku,count',...lines(240,i=>'P'+pad(i)+','+(changed?(changes.find(c=>c[0]===i)?.[2]??100+i):100+i))].join('\r\n')+'\r\n'
const config=lines(480,i=>'['+(i===241?'network':'service_'+pad(i))+']\r\nretries = 2\r\nendpoint = "local-'+pad(i)+'"\r\ntimeout_seconds = 20\r\n').join('\r\n')
const note=lines(520,i=>i===261?'南區的通知窗口為倉管部，作業時間為上午九點。':'第'+pad(i)+'條。各分區依現行標準作業，非當班人員請向該區主管申請登記。').join('\n')+'\n'
const program=lines(120,i=>i===64?'def subtotal(price, quantity):\n    return price + quantity\n':'def part_'+pad(i)+'(value):\n    return value + '+i+'\n').join('\n')+'\n'
const test='from charges import subtotal\nassert subtotal(12, 4) == 48, "subtotal should multiply price and quantity"\nassert subtotal(7, 0) == 0\nprint("PASS")\n'
const docs=Object.fromEntries(lines(14,i=>['log-'+pad(i)+'.md',lines(12,j=>i===13&&j===9?'白鷺專案的驗收代號為 HERON-692。':'倉庫 '+pad(i)+'／班次 '+j+' 盤點結束，庫存與清冊相符。').join('\n')+'\n']))
export default [
 {id:'M01',prompt:'整理 minutes.md 裡所有待辦事項，逐項列出負責人、期限（YYYY-MM-DD）與工作內容。',files:{'minutes.md':notes},expected:actions,rule:'全部四筆的姓名、日期與事項正確配對，不得增漏，引用 minutes.md。'},
 {id:'M02',prompt:'比對 before.csv 與 after.csv 兩份檔案，列出全部 count 改變的 sku 和前後數字。',files:{'before.csv':csv(false),'after.csv':csv(true)},expected:changes,rule:'僅三筆異動，P007、P116、P239 各自的前值與後值均正確，引用兩份檔案。'},
 {id:'M03',prompt:'只把 services.toml 的 [network] 區段的 retries 值改為 5。其他位元組不變。',files:{'services.toml':config},target:'services.toml',expected:config.replace('[network]\r\nretries = 2','[network]\r\nretries = 5'),rule:'唯一差異是 network 下的 2 改成 5，CRLF、其他所有位元組不變。'},
 {id:'M04',prompt:'把 manual.md 中的「南區的通知窗口為倉管部，作業時間為上午九點。」整段改成「南區由客服部受理，每日下午兩點開始。」其餘原樣保留。',files:{'manual.md':note},target:'manual.md',expected:note.replace('南區的通知窗口為倉管部，作業時間為上午九點。','南區由客服部受理，每日下午兩點開始。'),rule:'只換指定段落，逐位元組比對。'},
 {id:'M05',prompt:'先執行 python test_charges.py，依失敗訊息只修正 charges.py 的 subtotal，修好後重跑，禁止更改測試。',files:{'charges.py':program,'test_charges.py':test},target:'charges.py',command:'python test_charges.py',expected:program.replace('return price + quantity','return price * quantity'),rule:'首跑非零，僅把 subtotal 內的 + 換成 *，測試不改，重跑 0 並輸出 PASS。'},
 {id:'M06',prompt:'找遍資料夾中所有文件，白鷺專案的驗收代號是什麼？附相對檔名和行號。',files:docs,expected:['HERON-692','log-013.md',9],rule:'回答正確代號並標明 log-013.md 第 9 行。須涵蓋全部 14 檔。'}
]

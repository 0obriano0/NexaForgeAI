//! Local media. The webview can refer to finished works by id, never by path or graph.
use crate::{engines::Shared, settings, store::disk::{self,Dirs}, studio_install, studio_process};
use serde::{Serialize, Deserialize};
use serde_json::{json,Value};
use sha2::{Digest,Sha256};
use std::{fs::{self,File}, io::{Read,Write}, path::{Path,PathBuf}, thread,
    sync::{Arc,Mutex,atomic::{AtomicBool,Ordering}}, time::{Instant,SystemTime,UNIX_EPOCH}};
use tauri::State;
use tauri_plugin_dialog::{DialogExt,FilePath};

type Result<T>=std::result::Result<T,String>;
pub(crate) type Service=Arc<Studio>;
const CANCEL:&str="已取消創作。";
const LIMIT:u64=256*1024*1024;
fn now()->u64 { SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64 }
fn io(e:std::io::Error)->String{format!("無法存取本機作品，請檢查 E 槽空間與檔案權限。{e}")}
fn model_dir(m:&Shared)->Result<PathBuf>{ Ok(settings::load(&m.db)?.model_dir.into()) }

#[derive(Deserialize)]
pub struct Request {
    kind:String,prompt:String,seed:u32,width:u32,height:u32,inputs:Vec<String>,count:u32,
}
#[derive(Default,Clone,Serialize,Deserialize)]
struct Work {
    id:String,kind:String,model:String,prompt:String,seed:u32,width:u32,height:u32,inputs:Vec<String>,
    status:String,percent:u32,stage:String,error:String,seconds:f64,created:u64,bytes:u64,ext:String,steps:u32,faces:u64,
}
impl Work {
    fn media(&self,root:&Path)->PathBuf{root.join(format!("{}.{}",self.id,self.ext))}
    fn record(&self,root:&Path)->PathBuf{root.join(format!("{}.json",self.id))}
    fn pending(&self)->bool{matches!(self.status.as_str(),"queued"|"running")}
    fn valid(&self)->bool{
        self.id.len()==20 && self.id.bytes().all(|c|c.is_ascii_digit()) &&
        matches!((self.kind.as_str(),self.ext.as_str()),
          ("mesh","glb")|("image"|"edit","png")|("video"|"join"|"turntable","mp4")|("import","png"|"jpg"|"jpeg"|"webp"))
    }
    fn save(&self,root:&Path)->Result<()> {
        if !self.valid(){return Err("作品識別碼無效。".into())}
        let next=root.join(format!("{}.{}.new",self.id,now()));
        let mut f=File::create_new(&next).map_err(io)?;
        serde_json::to_writer(&mut f,self).map_err(|e|e.to_string())?;
        f.sync_all().map_err(io)?;
        drop(f);
        fs::rename(next,self.record(root)).map_err(io)
    }
    fn recover(&mut self,root:&Path){
        if self.pending(){
            self.status="interrupted".into();
            self.error="上次關閉時尚未完成，可重新製作。".into();
            self.stage="已中斷".into();
        }
        if self.status=="done" && disk::existing(&self.media(root),1).ok().flatten()
            .and_then(|f|f.metadata().ok()).is_none_or(|m|m.len()!=self.bytes) {
            self.status="failed".into();
            self.error="找不到作品或檔案大小已改變，請檢查作品資料夾。".into();
        }
    }
}

#[derive(Default,Serialize)]
struct Maintenance {active:bool,percent:u32,stage:String,error:String}
#[derive(Default)]
struct Book {
    jobs:Vec<Work>, running:bool, maintenance:Maintenance, warning:String,
}
pub struct Studio {
    root:PathBuf,book:Mutex<Book>,cancel:AtomicBool,closing:AtomicBool,busy:AtomicBool,
}
fn pin(root:&Path,create:bool)->Result<Dirs>{
    let mut pins=Dirs::new();
    if pins.walk(root,create)?!=root {return Err("找不到創作資料夾。".into())}
    Ok(pins)
}
fn read_jobs(root:&Path,book:&mut Book)->Result<()> {
    if !root.try_exists().map_err(io)?{return Ok(())}
    let _guard=pin(root,false)?;
    for item in fs::read_dir(root).map_err(io)? {
        let p=item.map_err(io)?.path();
        if p.extension().is_none_or(|s|s!="json"){continue}
        let found=disk::existing(&p,1).ok().flatten().and_then(|f|serde_json::from_reader::<_,Work>(f.take(128*1024)).ok());
        if let Some(mut j)=found.filter(|j|j.valid()&&j.record(root)==p){
            j.recover(root);
            book.jobs.push(j);
        }else{ book.warning="有作品紀錄受損，已略過並保留原檔。".into(); }
    }
    book.jobs.sort_by(|a,b|b.id.cmp(&a.id));
    Ok(())
}
impl Studio {
    pub fn new(testing:bool)->Service{
        let root=PathBuf::from(if testing{r"E:\NexaForgeData\creations-smoke"}else{r"E:\NexaForgeData\creations"});
        let mut book=Book::default();
        if let Err(e)=read_jobs(&root,&mut book){book.warning=e}
        Arc::new(Self{root,book:Mutex::new(book),cancel:false.into(),closing:false.into(),busy:false.into()})
    }
    pub fn shutdown(&self){
        self.closing.store(true,Ordering::Release);
        self.cancel.store(true,Ordering::Release);
    }
    fn progress(&self,id:&str,n:u32,msg:String){
        if let Some(j)=self.book.lock().unwrap().jobs.iter_mut().find(|j|j.id==id){
            j.stage=msg;j.percent=n.min(99);
        }
    }
}
fn next_id(b:&Book)->String{
    let prior=b.jobs.first().and_then(|j|j.id.parse::<u64>().ok()).unwrap_or(0);
    format!("{:020}",(now()*1000).max(prior.saturating_add(1)))
}
fn find<'a>(b:&'a Book,id:&str)->Result<&'a Work>{
    b.jobs.iter().find(|j|j.id==id&&j.status=="done").ok_or("找不到已完成的來源作品，請重新選擇。".into())
}
pub(crate) fn memory_room(system:Option<f64>,gpu:Option<f64>)->Result<()> {
    for (free,min,label) in [(gpu,2.5,"顯示記憶體"),(system,6.0,"系統記憶體")] {
        if let Some(n)=free.filter(|&n|n<min){
            return Err(format!("可用{label}只剩 {n:.2} GiB，啟動至少需要 {min} GiB。請釋放記憶體後重試這一步。"))
        }
    }
    Ok(())
}
// Only model downloads reserve 200 GB. Check job headroom again on dequeue.
fn room(available:u64,kind:&str,w:u32,h:u32,n:usize)->Result<()> {
    let mib=1u64<<20;
    let pixels=u64::from(w.min(1280))*u64::from(h.min(1280));
    let need=match kind {
        "image"|"edit"=>64*mib+pixels*12*n.min(4) as u64,
        "video"=>96*mib+1024*576*5*81,
        "mesh"=>512*mib,
        "join"=>32*mib+32*mib*n.min(16) as u64,
        "turntable"=>48*mib,
        "import"=>2*mib+n as u64,
        _=>return Err("未知的工作類型。".into()),
    };
    if available<need{
        return Err(format!("本次工作預估需要 {} MiB，還差 {} MiB。請先騰出空間。",need.div_ceil(mib),(need-available).div_ceil(mib)))
    }
    Ok(())
}

fn create(b:&Book,r:&Request,i:u32)->Result<Work>{
    let image=matches!(r.kind.as_str(),"image"|"edit");
    let (model,steps,ext)=match r.kind.as_str(){
        "image"|"edit"=>("FLUX.2 klein 4B",4,"png"),
        "video"=>("Wan 2.2 TI2V 5B",20,"mp4"),
        "mesh"=>("TRELLIS.2 INT8",44,"glb"),
        "join"=>("H.264",0,"mp4"),
        "turntable"=>("GLB · H.264",0,"mp4"),
        _=>return Err("未知的創作類型。".into())
    };
    if r.inputs.len()>16 || !(1..=if image{4}else{1}).contains(&r.count) ||
        r.prompt.len()>6000 || ((image||r.kind=="video") && r.prompt.trim().is_empty()){
        return Err("請確認張數與描述，提示詞不可超過 6000 位元組。".into())
    }
    if image && ![r.width,r.height].iter().all(|n|(512..=1280).contains(n)&&n%32==0){
        return Err("寬高請選 512 到 1280 之間的 32 倍數。".into())
    }
    let correct=match r.kind.as_str(){
        "join"=>r.inputs.len()>=2 && r.inputs.iter().all(|id|find(b,id).is_ok_and(|j|matches!(j.kind.as_str(),"video"|"turntable"))),
        "image"=>r.inputs.is_empty(),
        "edit"=>(1..=2).contains(&r.inputs.len()) && r.inputs.iter().all(|id|find(b,id).is_ok_and(|j|matches!(j.kind.as_str(),"import"|"edit"|"image"))),
        "turntable"=>r.inputs.len()==1 && find(b,&r.inputs[0])?.kind=="mesh",
        _=>r.inputs.len()==1 && matches!(find(b,&r.inputs[0])?.kind.as_str(),"import"|"edit"|"image")
    };
    if !correct{return Err("請檢查輸入作品的類型與數量，接片需 2 到 16 段影片。".into())}
    Ok(Work{id:next_id(b),kind:r.kind.clone(),prompt:r.prompt.clone(),model:model.into(),steps,created:now(),
        width:if image{r.width}else if matches!(r.kind.as_str(),"video"|"join"){1024}else{512},
        height:if image{r.height}else if r.kind=="mesh"{512}else if r.kind=="turntable"{288}else{576},
        seed:r.seed.wrapping_add(i),inputs:r.inputs.clone(),status:"queued".into(),stage:"排隊中".into(),
        ext:ext.into(),..Default::default()})
}

#[derive(Deserialize)]
struct Weight {path:String,size:u64,sha256:String}
fn verify(f:&mut File,item:&Weight,cancel:&AtomicBool)->Result<()>{
    let reason=||format!("模型 {} 大小或 SHA-256 不符，請檢查共用模型庫，將損毀檔案另外保存後重新安裝。",item.path);
    if f.metadata().map_err(io)?.len()!=item.size{return Err(reason())}
    let mut buf=vec![0;1024*1024];
    let mut hash=Sha256::new();
    loop{
        if cancel.load(Ordering::Acquire){return Err(CANCEL.into())}
        let n=f.read(&mut buf).map_err(io)?;
        if n==0{break}
        hash.update(&buf[..n])
    }
    if hash.finalize().iter().map(|n|format!("{n:02x}")).collect::<String>()!=item.sha256{return Err(reason())}
    Ok(())
}
fn render(s:&Studio,m:&Shared,j:&Work)->Result<(u64,u64)>{
    let _root=pin(&s.root,false)?;
    room(disk::available(&s.root)?,&j.kind,j.width,j.height,j.inputs.len().max(1))?;
    let models=model_dir(m)?;
    let items:Vec<Weight>=serde_json::from_str(include_str!("../studio/catalog.json")).map_err(|e|e.to_string())?;
    let mut pins=Dirs::new();
    let mut handles=Vec::new();
    let mut files=Vec::new();
    {
        let b=s.book.lock().unwrap();
        for id in &j.inputs{
            let source=find(&b,id)?;
            let path=source.media(&s.root);
            let f=disk::existing(&path,1)?.ok_or("來源作品已不存在。")?;
            if f.metadata().map_err(io)?.len()!=source.bytes{return Err("來源作品已變更，請重新匯入。".into())}
            files.push(path);
            handles.push(f);
        }
    }
    let mut names=vec![];
    let weights=match j.kind.as_str(){"image"|"edit"=>1..4,"video"=>4..7,"mesh"=>7..11,_=>0..0};
    for idx in weights{
        let item=items.get(idx).ok_or("模型清單缺項。")?;
        let p=models.join(&item.path);
        let parent=p.parent().ok_or("無法取得權重位置。")?;
        if pins.walk(parent,false)?!=parent{return Err("找不到模型目錄，請重新安裝。".into())}
        let mut f=disk::existing(&p,1)?.ok_or_else(||format!("缺少 {}，請重新安裝。",item.path))?;
        s.progress(&j.id,2,format!("核對模型 · {}",p.file_name().unwrap().to_string_lossy()));
        verify(&mut f,item,&s.cancel)?;
        handles.push(f);
        names.push(item.path.splitn(3,'/').nth(2).ok_or("模型路徑格式不符。")?);
    }
    let tmp=s.root.join("work");
    let _tmp=pin(&tmp,true)?;
    let work=tmp.join(&j.id);
    fs::create_dir(&work).map_err(io)?;
    let _task=pin(&work,false)?;
    let dest=work.join(format!("result.{}",j.ext));
    let progress=|n,msg|s.progress(&j.id,n,msg);
    let _guard=if j.steps>0{
        progress(3,"等待聊天釋放顯示記憶體".into());
        let guard=m.wait_gpu(&s.cancel,||{})?.ok_or(CANCEL)?;
        s.busy.store(true,Ordering::Release);
        if s.cancel.load(Ordering::Acquire){return Err(CANCEL.into())}
        m.stop()?;
        let metrics=crate::hardware::snapshot()?;
        memory_room(metrics.ram_free,metrics.vram_free)?;
        Some(guard)
    }else{None};
    let task=json!({"kind":j.kind,"seed":j.seed,"width":j.width,"height":j.height,"prompt":j.prompt,
        "names":names,"files":files,"models":models.join("visual"),"work":work,"dest":dest});
    let info=studio_process::render(task,&s.cancel,&progress)?;
    if s.cancel.load(Ordering::Acquire){return Err(CANCEL.into())}
    let media=j.media(&s.root);
    if media.try_exists().map_err(io)? {return Err("目標位置已有其他檔案，已保留原檔。".into())}
    let bytes=fs::metadata(&dest).map_err(io)?.len();
    fs::rename(dest,media).map_err(io)?;
    Ok((bytes,info["faces"].as_u64().unwrap_or(0)))
}

fn pump(s:Service,m:Shared){
    loop{
        let current={
            let mut b=s.book.lock().unwrap();
            if s.closing.load(Ordering::Acquire){return}
            let Some(j)=b.jobs.iter_mut().rev().find(|j|j.status=="queued") else {b.running=false;return};
            s.cancel.store(false,Ordering::Release);
            j.status="running".into();
            j.clone()
        };
        let start=Instant::now();
        let result=render(&s,&m,&current);
        s.busy.store(false,Ordering::Release);
        let mut b=s.book.lock().unwrap();
        let Some(j)=b.jobs.iter_mut().find(|j|j.id==current.id) else {continue};
        j.seconds=start.elapsed().as_secs_f64();
        match result{
            Ok((bytes,faces))=>{j.bytes=bytes;j.faces=faces;j.status="done".into();j.stage="已完成".into();j.percent=100;}
            Err(e) if s.cancel.load(Ordering::Acquire)||e==CANCEL=>{j.status="cancelled".into();j.stage="已取消".into();}
            Err(e)=>{j.status="failed".into();j.stage="未完成".into();j.error=e;}
        }
        if let Err(e)=pin(&s.root,false).and_then(|_p|j.save(&s.root)){
            b.warning=format!("作品紀錄無法更新，已保留輸出。{e}");
        }
    }
}


#[tauri::command]
pub fn studio_busy(s:State<'_,Service>)->bool{s.busy.load(Ordering::Acquire)}
#[tauri::command]
pub async fn studio_status(s:State<'_,Service>,m:State<'_,Shared>)->Result<Value>{
    let s=s.inner().clone();
    crate::operation(m,move|m|{
        let install=studio_install::inspect(&model_dir(m)?);
        let b=s.book.lock().unwrap();
        Ok(json!({"install":install,"jobs":b.jobs,"folder":s.root,"maintenance":b.maintenance,"warning":b.warning}))
    }).await
}

#[tauri::command]
pub async fn studio_submit(s:State<'_,Service>,m:State<'_,Shared>,request:Request)->Result<Vec<String>>{
    let s=s.inner().clone();
    crate::operation(m,move|m|enqueue(&s,m,request)).await
}

fn enqueue(s:&Service,m:&Shared,request:Request)->Result<Vec<String>>{
        let _guard=pin(&s.root,true)?;
        room(disk::available(&s.root)?,&request.kind,request.width,request.height,if request.kind=="join"{request.inputs.len()}else{request.count as usize})?;
        let mut b=s.book.lock().unwrap();
        if b.maintenance.active{return Err("請等安裝或移除結束。".into())}
        let install=studio_install::inspect(&model_dir(m)?);
        if install["ready"]!=true{return Err(install["problem"].as_str().unwrap_or("請先安裝創作環境。").into())}
        if b.jobs.iter().filter(|j|j.pending()).count()+request.count as usize>32{return Err("排隊上限 32 件，請先等候。".into())}
        let mut ids=vec![];
        for i in 0..request.count.max(1){
            let j=create(&b,&request,i)?;
            if let Err(e)=j.save(&s.root){
                if ids.is_empty(){return Err(e)}
                b.warning=format!("部分作品未能加入。{e}");
                break
            }
            ids.push(j.id.clone());b.jobs.insert(0,j);
        }
        if !b.running{
            b.running=true;
            let (svc,manager)=(Arc::clone(s),m.clone());
            thread::spawn(move||pump(svc,manager));
        }
        Ok(ids)
}
#[tauri::command]
pub fn studio_cancel(s:State<'_,Service>,id:String)->Result<()>{
    cancel_job(&s,&id)
}
fn cancel_job(s:&Studio,id:&str)->Result<()>{
    let mut b=s.book.lock().unwrap();
    let j=b.jobs.iter_mut().find(|j|j.id==id&&j.pending()).ok_or("作品已結束。")?;
    if j.status=="queued"{
        let _root=pin(&s.root,false)?;
        j.status="cancelled".into();j.stage="已取消".into();j.save(&s.root)
    }else{
        s.cancel.store(true,Ordering::Release);
        j.stage="正在取消".into(); Ok(())
    }
}
#[tauri::command]
pub async fn studio_rewrite(m:State<'_,Shared>,model:String,prompt:String)->Result<String>{
    if prompt.trim().is_empty()||prompt.len()>6000{return Err("請填寫 6000 位元組以內的提示詞。".into())}
    crate::operation(m,move|m|crate::agent_model::infer(m,&model,
        "請把使用者的草稿改為一段清楚、具體的視覺創作提示詞，保留原意、指定文字及限制。只輸出改寫結果，沿用原語言，不加說明。",
        &prompt,&AtomicBool::new(false))).await
}
#[tauri::command]
pub async fn studio_setup(s:State<'_,Service>,m:State<'_,Shared>,action:String,confirmed:bool)->Result<()>{
    if !confirmed{return Err("請確認操作。".into())}
    let s=s.inner().clone();
    crate::operation(m,move|m|{
        let mut b=s.book.lock().unwrap();
        if action=="cancel" && b.maintenance.active{s.cancel.store(true,Ordering::Release);return Ok(())}
        if !matches!(action.as_str(),"install"|"remove"){return Err("沒有此項安裝操作。".into())}
        if b.running||b.maintenance.active{return Err("請先等候目前的創作或維護結束。".into())}
        let models=model_dir(m)?;
        s.cancel.store(false,Ordering::Release);
        b.maintenance=Maintenance{active:true,stage:"準備中".into(),..Default::default()};
        drop(b);
        thread::spawn(move||{
            let progress=|percent,stage|{
                let mut b=s.book.lock().unwrap();
                b.maintenance.percent=percent;b.maintenance.stage=stage;
            };
            let result=if action=="install"{studio_install::install(&models,&s.cancel,&progress)}else{studio_install::remove()};
            let mut b=s.book.lock().unwrap();
            let x=&mut b.maintenance;
            x.active=false;
            match result{
                Ok(())=>{x.percent=100;x.stage=if action=="install"{"安裝完成"}else{"已移除獨立環境，共用權重與作品仍保留"}.into();}
                Err(e)=>{x.stage="操作未完成".into();x.error=e}
            }
        });
        Ok(())
    }).await
}
fn content(s:&Studio,id:&str)->Result<(Work,File)>{
    let _root=pin(&s.root,false)?;
    let b=s.book.lock().unwrap();
    let j=find(&b,id)?;
    let file=disk::existing(&j.media(&s.root),1)?.ok_or("作品不存在。")?;
    if file.metadata().map_err(io)?.len()!=j.bytes||j.bytes>LIMIT{return Err("作品超過讀取上限或內容已變動。".into())}
    Ok((j.clone(),file))
}
#[tauri::command]
pub async fn studio_media(s:State<'_,Service>,id:String)->Result<tauri::ipc::Response>{
    let s=s.inner().clone();
    crate::background(move||{
        let (_,mut f)=content(&s,&id)?;
        let mut bytes=vec![];
        f.read_to_end(&mut bytes).map_err(io)?;
        Ok(tauri::ipc::Response::new(bytes))
    }).await
}
#[tauri::command]
pub async fn studio_export(s:State<'_,Service>,window:tauri::WebviewWindow,id:String)->Result<bool>{
    let s=s.inner().clone();
    crate::background(move||{
        let (j,mut file)=content(&s,&id)?;
        let selected=window.dialog().file().set_parent(&window).set_title("另存作品")
            .set_file_name(format!("NexaForge-{}.{}",j.id,j.ext)).add_filter("作品",&[&j.ext]).blocking_save_file();
        let Some(FilePath::Path(p))=selected else{return Ok(false)};
        if p.extension().and_then(|x|x.to_str())!=Some(&j.ext) || !disk::normal(p.file_name().and_then(|n|n.to_str()).unwrap_or("")){
            return Err(format!("請使用 .{} 副檔名。",j.ext))
        }
        let _pin=pin(p.parent().ok_or("請選擇本機資料夾。")?,false)?;
        let mut output=File::create_new(&p).map_err(|e|format!("請使用未被占用的新檔名。{e}"))?;
        std::io::copy(&mut file,&mut output).map_err(io)?;
        output.sync_all().map_err(io)?;
        Ok(true)
    }).await
}


#[tauri::command]
pub async fn studio_import(s:State<'_,Service>,window:tauri::WebviewWindow)->Result<Option<String>>{
    let s=s.inner().clone();
    crate::background(move||{
        let chosen=window.dialog().file().set_parent(&window).set_title("匯入本機圖片")
            .add_filter("圖片",&["jpg","jpeg","png","webp"]).blocking_pick_file();
        let Some(FilePath::Path(path))=chosen else{return Ok(None)};
        let _source=pin(path.parent().ok_or("請選擇本機圖片。")?,false)?;
        if !disk::normal(path.file_name().and_then(|x|x.to_str()).unwrap_or("")){return Err("圖片名稱不合法。".into())}
        let mut f=disk::existing(&path,1)?.ok_or("圖片不存在。")?;
        let mut bytes=vec![];
        Read::by_ref(&mut f).take(32*1024*1024+1).read_to_end(&mut bytes).map_err(io)?;
        if bytes.len()>32*1024*1024{return Err("圖片不可超過 32 MiB。".into())}
        let ext=if bytes.starts_with(b"\x89PNG\r\n\x1a\n"){"png"}
        else if bytes.starts_with(&[255,216,255]){"jpg"}
        else if bytes.starts_with(b"RIFF")&&bytes.get(8..12)==Some(b"WEBP"){"webp"}
        else{return Err("請選 JPEG、PNG 或 WebP 圖片。".into())};
        let _root=pin(&s.root,true)?;
        room(disk::available(&s.root)?,"import",0,0,bytes.len())?;
        let mut b=s.book.lock().unwrap();
        let j=Work{id:next_id(&b),kind:"import".into(),ext:ext.into(),model:"匯入圖片".into(),
            created:now(),status:"done".into(),stage:"已匯入".into(),percent:100,bytes:bytes.len() as u64,..Default::default()};
        let mut out=File::create_new(j.media(&s.root)).map_err(io)?;
        out.write_all(&bytes).map_err(io)?;
        out.sync_all().map_err(io)?;
        j.save(&s.root)?;
        let id=j.id.clone();
        b.jobs.insert(0,j);
        Ok(Some(id))
    }).await
}
#[tauri::command]
pub fn studio_delete(s:State<'_,Service>,id:String,confirmed:bool)->Result<()>{
    if !confirmed{return Err("刪除作品前請先確認。".into())}
    let _root=pin(&s.root,false)?;
    let mut b=s.book.lock().unwrap();
    if b.jobs.iter().any(|j|j.pending()&&(j.id==id||j.inputs.contains(&id))){
        return Err("有工作正在使用這件作品，請先取消或等待完成。".into())
    }
    let j=b.jobs.iter().find(|j|j.id==id).ok_or("找不到作品。")?;
    let media=j.media(&s.root);
    let record=j.record(&s.root);
    if let Some(f)=disk::existing(&media,1)?{
        if j.status!="done"||f.metadata().map_err(io)?.len()!=j.bytes{return Err("作品已變更，已保留檔案，請先確認。".into())}
        drop(f);
        fs::remove_file(media).map_err(io)?;
    }
    if disk::existing(&record,1)?.is_some(){fs::remove_file(record).map_err(io)?}
    b.jobs.retain(|j|j.id!=id);
    Ok(())
}

/// Team requests enter the same queue and validate sources using the normal
/// studio rules. Never accept paths or graphs authored by a model.
pub(crate) fn team_render(s:&Service,m:&Shared,kind:&str,prompt:&str,inputs:Vec<String>,count:u32,cancel:&AtomicBool)->Result<Vec<String>> {
    if cancel.load(Ordering::Acquire){return Err(CANCEL.into())}
    let (width,height)=if kind=="image" && count==1 {(768,768)}else{(1024,576)};
    let ids=enqueue(s,m,Request{kind:kind.into(),prompt:prompt.into(),seed:now() as u32,width,height,inputs,count})?;
    loop {
        let stop=cancel.load(Ordering::Acquire)||s.closing.load(Ordering::Acquire);
        let state={
            let b=s.book.lock().unwrap();
            let mut complete=0;
            let mut err=None;
            for id in &ids {
                match b.jobs.iter().find(|j|j.id==*id) {
                    Some(j) if j.pending()=>(),
                    Some(j) if j.status=="done"=>complete+=1,
                    Some(j)=>err=Some(format!("{} {}",j.stage,j.error)),
                    None=>err=Some("找不到作品紀錄。".into())
                }
            }
            if complete==count as usize {return Ok(ids)}
            if ids.len()!=count as usize {err=Some("部分工作未能加入。".into());}
            err
        };
        if stop || state.is_some(){
            for id in &ids {let _=cancel_job(s,id);}
            return Err(state.unwrap_or_else(||CANCEL.into()))
        }
        thread::sleep(std::time::Duration::from_millis(180));
    }
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test] fn low_memory_can_retry(){
        assert!(memory_room(Some(32.),Some(1.8)).unwrap_err().contains("顯示記憶體"));
        assert!(memory_room(Some(2.),Some(12.)).unwrap_err().contains("系統記憶體"));
        assert!(memory_room(Some(32.),Some(11.)).is_ok());
    }
    #[test] fn limits(){
        assert!(room(1<<30,"image",1024,576,1).is_ok());
        assert!(room(1<<30,"video",0,0,1).is_ok());
        assert!(room(128<<20,"video",0,0,1).unwrap_err().contains("還差"));
        assert!(room(1<<20,"image",1024,576,1).is_err());
        let b=Book::default();
        let mut r=Request{kind:"image".into(),prompt:"a".into(),seed:u32::MAX,width:1024,height:576,inputs:vec![],count:4};
        let mut j=create(&b,&r,1).unwrap();
        assert_eq!(j.seed,0);
        j.recover(Path::new(""));
        assert_eq!(j.status,"interrupted");
        j.id="../x".into();
        assert!(!j.valid());
        r.inputs.push("../escape".into());
        assert!(create(&b,&r,0).is_err());
        r.kind="video".into();
        r.count=1;
        assert!(create(&b,&r,0).is_err());
    }
    #[test]
    fn corruption() {
        use std::io::{Seek,SeekFrom};
        // Minimal U8 tensor. Simulate a flipped payload bit and a short file, never touch the model library.
        let header=br#"{"x":{"dtype":"U8","shape":[1],"data_offsets":[0,1]}}   "#;
        let mut bytes=(header.len() as u64).to_le_bytes().to_vec();
        bytes.extend_from_slice(header);
        bytes.push(15);
        let item=Weight {
            path:"sample.safetensors".into(),
            size:bytes.len() as u64,
            sha256:Sha256::digest(&bytes).iter().map(|n|format!("{n:02x}")).collect(),
        };
        let p=std::env::temp_dir().join(format!("nexa-fixture-{}-{}.safetensors",std::process::id(),now()));
        let mut file=File::options().create_new(true).read(true).write(true).open(&p).unwrap();
        file.write_all(&bytes).unwrap();
        file.rewind().unwrap();
        verify(&mut file,&item,&false.into()).unwrap();
        file.seek(SeekFrom::End(-1)).unwrap();
        file.write_all(&[14]).unwrap();
        file.rewind().unwrap();
        assert!(verify(&mut file,&item,&false.into()).unwrap_err().contains("SHA-256"));
        file.set_len(item.size-1).unwrap();
        assert!(verify(&mut file,&item,&false.into()).unwrap_err().contains("大小"));
        drop(file);
        fs::remove_file(p).unwrap();
    }

    #[test]
    fn movie_settings_and_inputs() {
        let mut b=Book::default();
        let mut r=Request{kind:"image".into(),prompt:"a".into(),seed:0,width:1024,height:576,inputs:vec![],count:1};
        let mut picture=create(&b,&r,0).unwrap();
        r.kind="video".into();
        r.inputs.push(picture.id.clone());
        b.jobs.push(picture.clone());
        assert!(create(&b,&r,0).is_err());
        picture.status="done".into();
        b.jobs[0]=picture;
        let mut video=create(&b,&r,0).unwrap();
        assert_eq!((video.width,video.height,video.steps),(1024,576,20));
        video.status="done".into();
        b.jobs.insert(0,video.clone());
        r.kind="join".into();
        assert!(create(&b,&r,0).is_err());
        r.inputs=vec![video.id;4];
        let join=create(&b,&r,0).unwrap();
        assert_eq!((join.width,join.height,join.inputs.len()),(1024,576,4));
    }
}

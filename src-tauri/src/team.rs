//! Local team scheduling. Model outputs are data, never authority.
mod storage;
mod flow;
mod plot;

use crate::{engines::Shared,studio::Service};
use serde::{Deserialize,Serialize};
use std::{collections::BTreeSet,path::PathBuf,sync::{Arc,Mutex,atomic::{AtomicBool,Ordering}}};
use tauri::State;
type Result<T>=std::result::Result<T,String>;
const MAX_STEPS:usize=16;
const MAX_HISTORY:usize=20;

#[derive(Clone,Debug,Serialize,Deserialize)]
pub struct Team {
    pub id:i64,pub title:String,pub goal:String,pub mode:String,pub model:String,pub reviewer:String,
    pub status:String,pub message:String,pub steps:Vec<Step>,pub documents:Vec<String>,pub inputs:Vec<String>,
}
#[derive(Clone,Debug,Serialize,Deserialize)]
pub struct Step {
    #[serde(default)] plot:Option<plot::Report>,
    #[serde(default)] checking:bool,
    pub id:i64,pub title:String,pub kind:String,pub model:String,pub instruction:String,pub input:String,pub output:String,
    pub status:String,pub error:String,pub attempts:u32,pub assets:Vec<String>,pub choice:String,pub history:Vec<String>,
}
impl Step {
    fn new(title:&str,kind:&str,model:&str,instruction:&str)->Self{
        Self{plot:None,checking:false,id:0,title:title.into(),kind:kind.into(),model:model.into(),instruction:instruction.into(),input:String::new(),
            output:String::new(),status:"waiting".into(),error:String::new(),attempts:0,assets:vec![],choice:String::new(),history:vec![]}
    }
    fn archive(&mut self) {
        if self.history.len()>=MAX_HISTORY {self.history.remove(0);}
        self.history.push(serde_json::json!({"attempt":self.attempts,"status":self.status,"model":self.model,
            "instruction":self.instruction,"input":self.input,"output":self.output,"assets":self.assets,
            "choice":self.choice,"error":self.error,"plot":self.plot}).to_string());
    }
    // Running attempts were charged at dispatch in v0.7.0. Reimburse exactly
    // once, including when recovering a pre-upgrade record after a crash.
    fn interrupt(&mut self,reason:&str){
        if self.checking {
            self.checking=false;
            self.status="review".into();
            self.error=reason.into();
            return;
        }
        self.attempts=self.attempts.saturating_sub(1);
        self.error=reason.into();
        self.archive();
        self.reset();
    }
    fn reset(&mut self) {
        self.plot=None;
        self.checking=false;
        self.output.clear();self.input.clear();self.error.clear();self.assets.clear();self.choice.clear();
        self.status="waiting".into();
    }
}

#[derive(Clone,Serialize,Deserialize)]
struct Record {
    team:Team,
    #[serde(default)] overrides:BTreeSet<i64>,
    #[serde(default)] planning:bool,
    #[serde(default)] approved:bool,
    #[serde(default)] answers:std::collections::BTreeMap<i64,String>,
    #[serde(default)] input_kinds:std::collections::BTreeMap<String,String>,
}
#[derive(Deserialize)]
pub struct Request {
    title:String,goal:String,mode:String,parent:Option<i64>,model:String,reviewer:String,
    documents:Vec<String>,inputs:Vec<String>,
}
#[derive(Default,Clone)]
pub struct TeamState { inner:Arc<Mutex<Control>>, ready:Arc<std::sync::Condvar> }
#[derive(Default)]
struct Control { closing:bool,queue:Vec<Active> }
struct Active { id:i64,cancel:Arc<AtomicBool>,model:String,deferred:bool }
impl Control {
    fn schedule(&mut self,entry:Active) {
        // Prefer one immediate model reuse. A waiting team may be passed at most once.
        if self.queue.len()>1 && self.queue[0].model==entry.model && self.queue[1].model!=entry.model && !self.queue[1].deferred {
            self.queue[1].deferred=true;
            self.queue.insert(1,entry);
        }else{self.queue.push(entry);}
    }
}

impl TeamState {
    pub(crate) fn restore(&self, db:&std::path::Path, name:&str)->Result<String>{
        let control=self.inner.lock().map_err(|_|"無法鎖定團隊。")?;
        if !control.queue.is_empty(){return Err("請先暫停團隊，再還原聊天。".into());}
        crate::backup::restore(db,name)
    }
    pub fn shutdown(&self) {
        let mut ctl=self.inner.lock().unwrap_or_else(|e|e.into_inner());
        ctl.closing=true;
        for active in &ctl.queue{active.cancel.store(true,Ordering::Release);}
        self.ready.notify_all();
    }
}

fn bounded(s:&str,max:usize,label:&str)->Result<()>{
    if s.trim().is_empty()||s.len()>max||s.contains('\0'){
        return Err(format!("{label}不可留空或超過 {max} 位元組。"));
    }
    Ok(())
}
fn asset(id:&str)->bool{id.len()==20&&id.bytes().all(|b|b.is_ascii_digit())}
fn text_kind(kind:&str)->bool{matches!(kind,"text"|"bible"|"board")}
fn model_ok(m:&Shared,path:&str)->Result<()> {
    if !m.library()?.models.iter().any(|model|model.path.to_string_lossy().replace('\\',"/")
        .eq_ignore_ascii_case(&path.replace('\\',"/"))) {
        return Err("請選擇已安裝的本機聊天模型。".into());
    }
    Ok(())
}

fn directory(m:&Shared)->Result<PathBuf>{m.db.parent().map(std::path::Path::to_owned).ok_or_else(||"找不到團隊資料夾。".into())}

#[tauri::command]
pub async fn team_list(state:State<'_,Shared>,team:State<'_,TeamState>)->Result<Vec<Team>>{
    let controller=team.inner().clone();
    crate::operation(state,move|m|{
        let ctl=controller.inner.lock().map_err(|_|"團隊狀態無法存取。")?;
        let conn=storage::open(&directory(m)?)?;
        storage::recover(&conn,&ctl.queue)?;
        let mut teams:Vec<_>=storage::list(&conn)?.into_iter().map(|r|r.team).collect();
        if let Some(first)=ctl.queue.first(){
            let title=teams.iter().find(|t|t.id==first.id).map(|t|t.title.clone()).unwrap_or_default();
            for (n,job) in ctl.queue.iter().enumerate().skip(1){
                if let Some(t)=teams.iter_mut().find(|t|t.id==job.id && t.status=="running"){
                    t.message=format!("等候「{title}」釋出工作佇列，前面還有 {n} 件。");
                }
            }
        }
        Ok(teams)
    }).await
}

#[tauri::command]
pub async fn team_create(state:State<'_,Shared>,studio:State<'_,Service>,team:State<'_,TeamState>,request:Request)->Result<Team>{
    let mut input_kinds=std::collections::BTreeMap::new();
    if request.inputs.len()>12||request.inputs.iter().any(|id|!asset(id)){
        return Err("最多可加入 12 件已完成的本機作品。".into());
    }
    if !request.inputs.is_empty(){
        let view=crate::studio::studio_status(studio.clone(),state.clone()).await?;
        let jobs=view["jobs"].as_array().ok_or("無法取得工作室作品清單。")?;
        for id in &request.inputs{
            let kind=jobs.iter().find(|job|job["id"]==*id&&job["status"]=="done")
                .and_then(|job|job["kind"].as_str()).ok_or("起始作品已遺失或尚未完成。")?;
            if input_kinds.insert(id.clone(),kind.to_owned()).is_some(){
                return Err("起始作品不可重複選擇。".into());
            }
        }
    }
    let studio=studio.inner().clone();
    let controller=team.inner().clone();
    crate::operation(state,move|m|flow::create(&controller,m.clone(),studio,request,input_kinds)).await
}

#[tauri::command]
pub async fn team_action(state:State<'_,Shared>,studio:State<'_,Service>,team:State<'_,TeamState>,
    id:i64,action:String,step:Option<i64>,value:Option<String>,model:Option<String>,choice:Option<String>)->Result<Team>{
    let studio=studio.inner().clone();
    let controller=team.inner().clone();
    crate::operation(state,move|m|flow::action(&controller,m.clone(),studio,id,&action,step,value,model,choice)).await
}

// A chat snapshot may predate a team. Keep its real tree nodes and reserve
// their ids before the restored SQLite image can allocate ordinary chat ids.
pub(crate) fn preserve_nodes(db:&std::path::Path, image:&rusqlite::Transaction)->Result<()>{
    let folder=db.parent().ok_or("找不到聊天資料夾。")?;
    if !folder.join("team.sqlite3").try_exists().map_err(|e|e.to_string())?{return Ok(())}
    let mut records=storage::list(&storage::open(folder)?)?;
    records.sort_by_key(|r|r.team.id);
    let nodes=crate::chat::nodes(db)?;
    let err=|e:rusqlite::Error|e.to_string();
    for r in records{
        for id in std::iter::once(r.team.id).chain(r.team.steps.iter().map(|s|s.id)){
            let n=nodes.iter().find(|n|n.id==id).ok_or("團隊節點缺失，已停止還原並保留目前資料。")?;
            let found:i64=image.query_row("SELECT count(*) FROM nodes WHERE id=?1",[id],|r|r.get(0)).map_err(err)?;
            if found>0 {
                let matches:bool=image.query_row("SELECT kind='chat' AND title=?2 AND NOT EXISTS(SELECT 1 FROM messages WHERE node=?1) FROM nodes WHERE id=?1",rusqlite::params![id,n.title],|r|r.get(0)).map_err(err)?;
                if !matches{return Err("備份中的聊天與現有團隊編號衝突，已保留目前資料。".into())}
                continue;
            }
            image.execute("INSERT INTO nodes(id,parent,kind,title,model,prompt,thinking) VALUES(?1,(SELECT id FROM nodes WHERE id=?2),'chat',?3,?4,NULL,0)",
                rusqlite::params![id,n.parent,n.title,n.model]).map_err(err)?;
        }
    }
    Ok(())
}

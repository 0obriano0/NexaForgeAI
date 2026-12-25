use serde::{Serialize,Deserialize};
use std::path::{Path,PathBuf};
pub(crate) mod disk;
mod hub;
mod queue;

#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(rename_all="camelCase")]
pub struct Part {
    pub name:String, // HF relative path, local basename is the last component
    pub bytes:u64,
    pub sha256:String,
}

#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(rename_all="camelCase")]
pub struct Offer {
    pub repo:String,
    pub revision:String,
    pub title:String,
    pub quant:String,
    pub parts:Vec<Part>,
    pub license:String, // SPDX id or empty
    pub commercial:String, // yes/no/unknown/conditional
    pub publisher_kind:String, // official/conversion/unknown
    pub updated:Option<String>,
    pub downloads:Option<u64>,
    pub architecture:String,
    pub support:String, // supported/unsupported/unknown
    pub blocked:Option<String>,
    pub description:String,
    #[serde(default)] pub layers:Option<u32>,
    #[serde(default)] pub moe:bool,
    #[serde(default)] pub lazy_bytes:u64,
}

impl Offer {
    pub fn size(&self)->u64 {self.parts.iter().fold(0u64,|a,p|a.saturating_add(p.bytes))}
    pub fn key(&self)->String {format!("{}@{}:{}",self.repo,self.revision,self.parts.first().map(|p|p.name.as_str()).unwrap_or(&self.quant))}
}

use std::{collections::HashMap,sync::{Arc,Mutex}};
use tauri::State;
use crate::{background,engines::Shared};
use queue::{Queue,Task};

pub struct Store {
    root:PathBuf,
    manager:Shared,
    offers:Mutex<HashMap<String,Offer>>,
    queue:Arc<Queue>,
}
type Shop=Arc<Store>;

fn recommendations()->Result<Vec<Offer>,String>{
    serde_json::from_str(include_str!("store/recommended.json")).map_err(|_|"無法讀取內建推薦。".into())
}

#[derive(Serialize)]
#[serde(rename_all="camelCase")]
struct Listing {
    #[serde(flatten)]
    offer:Offer,
    key:String,
    size_bytes:u64,
    installed:Option<PathBuf>,
    destination:PathBuf,
}

#[derive(Serialize)]
pub struct Results {
    offers:Vec<Listing>,
    warning:Option<String>,
}

impl Store {
    pub fn new(folder:&Path,manager:Shared)->Shop {
        // A download stays on the volume the user confirmed, even if settings change.
        let root=crate::settings::load(&manager.db).map(|s|PathBuf::from(s.model_dir)).unwrap_or_default();
        Arc::new(Self{queue:Queue::open(folder,root.clone()),root,manager,offers:Mutex::default()})
    }

    fn installed(&self)->Result<Vec<crate::engines::catalog::Model>,String>{
        Ok(self.manager.library()?.models)
    }

    fn list(&self,offers:Vec<Offer>)->Result<Results,String>{
        let installed=self.installed();
        let current=PathBuf::from(crate::settings::load(&self.manager.db)?.model_dir);
        let changed=current!=self.root;
        let warning=installed.as_ref().err().cloned().or_else(||disk::available(&self.root).err());
        let models=installed.unwrap_or_default();
        let known=recommendations()?;
        let table=self.manager.architecture_table();
        let mut rows=vec![];
        for mut o in offers {
            if let Some(k)=known.iter().find(|k|k.repo==o.repo && k.parts==o.parts && !o.parts.is_empty()){
                o.layers=k.layers;
                o.moe=k.moe;
                o.lazy_bytes=k.lazy_bytes;
                o.architecture.clone_from(&k.architecture);
                o.publisher_kind.clone_from(&k.publisher_kind);
                o.description.clone_from(&k.description);
            }
            classify(&mut o,table);
            if changed {o.blocked.get_or_insert("模型資料夾已變更，請重開程式後再下載。".into());}
            let key=o.key();
            let size_bytes=o.size();
            let installed=find_model(&models,&o);
            let destination=match disk::destination(&self.root,&o){
                Ok(p)=>p,
                Err(e)=>{if installed.is_none(){o.blocked.get_or_insert(e);} self.root.clone()}
            };
            rows.push(Listing{key,size_bytes,installed,destination,offer:o});
        }
        let mut cache=self.offers.lock().unwrap();
        if cache.len()+rows.len()>1500 {cache.clear()}
        for row in &rows {cache.insert(row.key.clone(),row.offer.clone());}
        Ok(Results{offers:rows,warning})
    }
}

fn find_model(models:&[crate::engines::catalog::Model],o:&Offer)->Option<PathBuf>{
    models.iter().find(|m|!o.parts.is_empty() && m.parts.len()==o.parts.len() &&
        m.parts.iter().zip(&o.parts).all(|(a,b)|a.size_bytes==b.bytes &&
            a.sha256.as_ref().is_some_and(|h|h.eq_ignore_ascii_case(&b.sha256))))
        .map(|m|m.path.clone())
}

#[tauri::command]
pub async fn store_home(state:State<'_,Shop>)->Result<Results,String>{
    let s=state.inner().clone();
    background(move||s.list(recommendations()?)).await
}

#[tauri::command]
pub async fn store_online()->Result<(),String>{background(hub::online).await}

#[tauri::command]
pub async fn store_search(state:State<'_,Shop>,query:String)->Result<Results,String>{
    let s=state.inner().clone();
    background(move||s.list(hub::search(query.trim())?)).await
}

#[tauri::command]
pub async fn store_status(state:State<'_,Shop>)->Result<Vec<Task>,String>{
    state.queue.status()
}

#[tauri::command]
pub async fn store_download(state:State<'_,Shop>,key:String)->Result<(),String>{
    let s=state.inner().clone();
    background(move||{
        let o=s.offers.lock().unwrap().get(&key).cloned().ok_or("請重新搜尋並確認版本。")?;
        if find_model(&s.installed()?,&o).is_some(){return Err("已安裝，請直接開始聊天。".into())}
        if PathBuf::from(crate::settings::load(&s.manager.db)?.model_dir)!=s.root {
            return Err("模型資料夾已變更，請重開程式後重新確認。".into())
        }
        s.queue.add(o)
    }).await
}

#[tauri::command]
pub async fn store_action(state:State<'_,Shop>,key:String,action:String)->Result<(),String>{
    let q=state.queue.clone();
    background(move||q.action(&key,&action)).await
}

fn classify(o:&mut Offer,table:Option<&str>){
    if o.support=="unsupported"{return}
    let name=o.architecture.trim();
    o.support=if table.is_some_and(|rows|rows.lines().any(|row|row.eq_ignore_ascii_case(name))) {
        "supported"
    }else{"unknown"}.into()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn support_follows_engine_not_publisher(){
        let table=include_str!("engines/b13368-architectures.txt");
        let mut o=recommendations().unwrap().remove(2);
        assert_eq!(o.description,"顯示記憶體較小時的替代選擇。");
        for repo in ["Qwen/Qwen3-8B-GGUF","unsloth/Qwen3-8B-GGUF","other/quant"]{
            o.repo=repo.into();
            for arch in ["qwen3","qwen35","qwen4exp","gemma4"]{
                o.architecture=arch.into();
                classify(&mut o,Some(table));
                assert_eq!(o.support,"supported");
                classify(&mut o,None);
                assert_eq!(o.support,"unknown");
            }
        }
        for arch in ["unknown","(unknown)","qwen3-extra",""]{
            o.architecture=arch.into();
            classify(&mut o,Some(table));
            assert_eq!(o.support,"unknown");
        }
        o.support="unsupported".into();
        o.architecture="clip".into();
        classify(&mut o,Some(table));
        assert_eq!(o.support,"unsupported");
    }
}

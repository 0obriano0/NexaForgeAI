//! The manifest is the only source of installed models. The private queue
//! stores intent, never credentials, signed links or trusted byte offsets.
use super::{disk,hub,Offer};
use rusqlite::Connection;
use serde::{Deserialize,Serialize};
use std::{
    io::{Read,Write}, path::{Path,PathBuf},
    sync::{Arc,Mutex}, time::{Duration,Instant},
};

#[derive(Clone,Serialize,Deserialize)]
#[serde(rename_all="camelCase")]
pub struct Task {
    key:String,title:String,quant:String,state:String,
    received:u64,total:u64,speed:u64,error:Option<String>,installed:Option<PathBuf>,
    #[serde(default)] retained_bytes:u64,
    #[serde(default)] cleanup_error:Option<String>,
    #[serde(default)] cleaning:bool,
    // A delete confirmation applies only to this process, never replay it at startup.
    #[serde(skip)] discard:bool,
}

#[derive(Clone,Serialize,Deserialize)]
struct Job {offer:Offer,task:Task,#[serde(default)] root:PathBuf}

#[derive(Default)]
struct Data {active:Option<String>,jobs:Vec<Job>,busy:bool,failure:Option<String>}

pub struct Queue {root:PathBuf,db:PathBuf,data:Mutex<Data>}

fn io(e:std::io::Error)->String{format!("模型檔案讀寫失敗，請檢查磁碟與可用空間。{e}")}
fn db_error(e:rusqlite::Error)->String{format!("無法保存下載佇列。{e}")}
fn check(o:&Offer)->Result<(),String>{
    if let Some(e)=&o.blocked{return Err(e.clone())}
    if o.support=="unsupported"{return Err("目前的引擎不支援這個架構。".into())}
    if o.parts.is_empty() || o.size()==u64::MAX || o.parts.iter().any(|p|p.bytes==0 ||
        p.sha256.len()!=64 || !p.sha256.bytes().all(|c|c.is_ascii_hexdigit())){
        return Err("來源缺少完整大小或 SHA-256，無法安全下載。".into())
    }
    Ok(())
}

fn space(free:u64,needed:u64)->Result<(),String>{
    // Keep room for the manifest transaction and filesystem metadata.
    let missing=needed.saturating_add(8*1024*1024).saturating_sub(free);
    if missing>0 {return Err(format!("硬碟空間不足，還差 {} MiB（含 8 MiB 安全空間）。",missing.div_ceil(1024*1024)))}
    Ok(())
}

fn read_queue(db:&Path)->Result<Vec<Job>,String>{
    if !db.try_exists().map_err(io)?{return Ok(vec![])}
    let conn=Connection::open(db).map_err(db_error)?;
    conn.execute_batch("CREATE TABLE IF NOT EXISTS downloads (id INTEGER PRIMARY KEY, jobs TEXT NOT NULL)").map_err(db_error)?;
    let raw:String=conn.query_row("SELECT COALESCE((SELECT jobs FROM downloads WHERE id=1),'[]')",[],|r|r.get(0)).map_err(db_error)?;
    let mut jobs:Vec<Job>=serde_json::from_str(&raw).map_err(|_|"下載佇列已損毀，未改寫原檔。")?;
    for j in &mut jobs {
        if matches!(j.task.state.as_str(),"queued"|"downloading"|"verifying"){
            j.task.state="paused".into();
            j.task.speed=0;
        }
    }
    Ok(jobs)
}

fn lengths(paths:&[PathBuf],o:&Offer)->Result<Vec<u64>,String>{
    paths.iter().zip(&o.parts).map(|(path,p)|{
        let n=if path.try_exists().map_err(io)?{path.metadata().map_err(io)?.len()}else{0};
        if n>p.bytes{return Err(format!("{} 暫存大小超過來源，已停止。",p.name))}
        Ok(n)
    }).collect()
}

fn settle_cancellation(root:&Path,j:&mut Job){
    let t=&mut j.task;
    let remove=std::mem::take(&mut t.discard);
    t.cleaning=false;
    t.cleanup_error=None;
    if j.root!=root {
        t.cleanup_error=Some("請切回原來的模型資料夾並重開程式，才能確認片段。".into());
        return
    }
    if remove {
        if let Err(e)=disk::cleanup(root,&j.offer){t.cleanup_error=Some(e);}
    }
    match disk::retained(root,&j.offer){
        Ok(n)=>{t.retained_bytes=n;t.received=n.min(t.total);}
        Err(e)=>{t.retained_bytes=0;t.cleanup_error.get_or_insert(e);}
    }
}

impl Queue {
    pub fn open(folder:&Path,root:PathBuf)->Arc<Self>{
        let db=folder.join("store.sqlite3");
        let mut d=Data::default();
        match read_queue(&db){
            Ok(jobs)=>d.jobs=jobs,
            Err(e)=>d.failure=Some(e)
        }
        for j in &mut d.jobs {
            if j.root.as_os_str().is_empty(){j.root=root.clone()}
            if j.task.state=="canceled"{
                settle_cancellation(&root,j);
                continue;
            }
            if j.root!=root {
                if j.task.state=="completed"{j.task.installed=None;}
                continue;
            }
            if matches!(j.task.state.as_str(),"paused"|"error") {
                if let Ok(Some(path))=disk::published(&root,&j.offer){
                    j.task.installed=Some(path);
                    j.task.state="completed".into();
                    j.task.received=j.task.total;
                }else if let Ok(lens)=disk::prepare(&root,&j.offer).and_then(|p|lengths(&p,&j.offer)){
                    j.task.received=lens.iter().sum();
                }
            }
        }
        Arc::new(Self{root,db,data:Mutex::new(d)})
    }

    fn save(&self,jobs:&[Job])->Result<(),String>{
        let raw=serde_json::to_string(jobs).map_err(|_|"無法編碼下載狀態。")?;
        let db=Connection::open(&self.db).map_err(db_error)?;
        db.execute_batch("CREATE TABLE IF NOT EXISTS downloads (id INTEGER PRIMARY KEY, jobs TEXT NOT NULL)").map_err(db_error)?;
        db.execute("INSERT OR REPLACE INTO downloads VALUES (1,?1)",[raw]).map_err(db_error)?;
        Ok(())
    }

    pub fn status(&self)->Result<Vec<Task>,String>{
        let d=self.data.lock().unwrap();
        if let Some(e)=&d.failure{return Err(e.clone())}
        Ok(d.jobs.iter().map(|j|j.task.clone()).collect())
    }

    fn admit(&self,jobs:&[Job],o:&Offer)->Result<u64,String>{
        check(o)?;
        let paths=disk::prepare(&self.root,o)?;
        let received=lengths(&paths,o)?.iter().sum();
        let mut need=o.size().saturating_sub(received);
        for j in jobs.iter().filter(|j|j.task.key!=o.key() && matches!(j.task.state.as_str(),"queued"|"downloading"|"verifying")){
            if j.offer.parts.len()==o.parts.len() && j.offer.parts.iter().zip(&o.parts).all(|(a,b)|a.sha256.eq_ignore_ascii_case(&b.sha256)){return Err("這個檔案已在下載佇列。".into())}
            need=need.saturating_add(j.task.total.saturating_sub(j.task.received));
        }
        space(disk::available(&self.root)?,need)?;
        Ok(received)
    }

    pub fn add(self:&Arc<Self>,offer:Offer)->Result<(),String>{
        let mut d=self.data.lock().unwrap();
        if let Some(e)=&d.failure{return Err(e.clone())}
        let key=offer.key();
        if d.jobs.iter().any(|j|j.task.key==key && (j.task.cleaning || !matches!(j.task.state.as_str(),"completed"|"canceled"))){
            return Err("已在佇列，請從下載清單繼續。".into())
        }
        let received=self.admit(&d.jobs,&offer)?;
        let task=Task{key:key.clone(),title:offer.title.clone(),quant:offer.quant.clone(),state:"queued".into(),
            received,total:offer.size(),speed:0,error:None,installed:None,retained_bytes:0,cleanup_error:None,cleaning:false,discard:false};
        let mut jobs=d.jobs.clone();
        jobs.retain(|j|j.task.key!=key);
        jobs.push(Job{offer,task,root:self.root.clone()});
        self.save(&jobs)?;
        d.jobs=jobs;
        self.wake(&mut d);
        Ok(())
    }

    pub fn action(self:&Arc<Self>,key:&str,action:&str)->Result<(),String>{
        let mut d=self.data.lock().unwrap();
        if let Some(e)=&d.failure{return Err(e.clone())}
        let mut jobs=d.jobs.clone();
        let j=jobs.iter_mut().find(|j|j.task.key==key).ok_or("找不到下載工作。")?;
        let t=&mut j.task;
        if t.cleaning {return Err("正在關閉下載檔案，請稍候。".into())}
        let state=match (action,t.state.as_str()) {
            ("cancel"|"discard","queued"|"paused"|"downloading"|"error")=>"canceled",
            ("retry","canceled") if t.installed.is_none() && t.cleanup_error.is_some()=>"canceled",
            ("clear","canceled") if t.installed.is_none() && t.cleanup_error.is_none() && t.retained_bytes>0=>"canceled",
            ("pause","queued"|"downloading")=>"paused",
            ("resume","paused"|"error")=>{
                if j.root!=self.root{return Err("模型庫已變更，請切回原來的位置並重開程式，或取消後重新下載。".into())}
                t.received=self.admit(&d.jobs,&j.offer)?;
                "queued"
            }
            _=>return Err("下載狀態已變更，請再確認。".into())
        };
        t.state=state.into();
        t.error=None;
        t.speed=0;
        if state=="canceled"{
            t.cleaning=true;
            // A retry only rechecks identity and size. Never replay a failed deletion.
            t.discard=matches!(action,"clear"|"discard");
        }
        // Commit cancellation before touching any file. A transfer holds a
        // handle until it observes the state and exits, including on timeout.
        self.save(&jobs)?;
        d.jobs=jobs;
        if state=="canceled" && d.active.as_deref()!=Some(key){
            let j=d.jobs.iter_mut().find(|j|j.task.key==key).unwrap();
            settle_cancellation(&self.root,j);
            self.save(&d.jobs)?;
        }
        self.wake(&mut d);
        Ok(())
    }

    fn wake(self:&Arc<Self>,d:&mut Data){
        if d.busy{return}
        d.busy=true;
        let q=self.clone();
        std::thread::spawn(move||q.work());
    }

    fn work(&self){
        loop {
            let offer={
                let mut d=self.data.lock().unwrap();
                let Some(j)=d.jobs.iter_mut().find(|j|j.task.state=="queued") else{d.busy=false;return};
                j.task.state="downloading".into();
                let offer=j.offer.clone();
                d.active=Some(offer.key());
                offer
            };
            let key=offer.key();
            let result=self.transfer(&offer);
            let mut d=self.data.lock().unwrap();
            d.active=None;
            if let Some(j)=d.jobs.iter_mut().find(|j|j.task.key==key){
                if j.task.state=="canceled"{
                    settle_cancellation(&self.root,j);
                    if let Err(e)=self.save(&d.jobs){d.failure=Some(e);d.busy=false;return}
                    continue
                }
                let t=&mut j.task;
                // A pause, cancellation or immediate resume can race a blocked read.
                if matches!(t.state.as_str(),"downloading"|"verifying"){
                    t.speed=0;
                    match result {
                        Ok(path)=>{t.state="completed".into();t.installed=Some(path);}
                        Err(e)=>{t.state="error".into();t.error=Some(e);}
                    }
                    if let Err(e)=self.save(&d.jobs){d.failure=Some(e); d.busy=false;return}
                }
            }
        }
    }

    fn update(&self,key:&str,received:u64,speed:u64,verify:bool)->Result<(),String>{
        let mut d=self.data.lock().unwrap();
        let t=&mut d.jobs.iter_mut().find(|j|j.task.key==key).ok_or("已取消")?.task;
        if t.state!="downloading"{return Err("已中斷".into())}
        t.received=received;
        t.speed=speed;
        if verify {t.state="verifying".into()}
        Ok(())
    }

    fn transfer(&self,o:&Offer)->Result<PathBuf,String>{
        check(o)?;
        let key=o.key();
        let paths=disk::prepare(&self.root,o)?;
        let lens=lengths(&paths,o)?;
        let mut done:u64=lens.iter().sum();
        space(disk::available(&self.root)?,o.size().saturating_sub(done))?;
        let mut buf=vec![0u8;256*1024];
        let mut start=Instant::now();
        let mut last=done;
        let mut rate=0;
        for (i,p) in o.parts.iter().enumerate(){
            self.update(&key,done,rate,false)?;
            if lens[i]==p.bytes{continue}
            let mut f=disk::open_stage(&self.root,o,i)?;
            use std::io::{Seek,SeekFrom};
            if f.seek(SeekFrom::End(0)).map_err(io)?!=lens[i]{return Err("暫存檔大小已變更。".into())}
            let mut response=hub::stream(o,p,lens[i])?;
            let mut left=p.bytes-lens[i];
            // The local QA run deliberately lasts longer than a minute even on
            // a fast link. The release binary has no rate limiter.
            #[cfg(debug_assertions)]
            let paced=(std::env::var("NEXA_AUTOMATION").as_deref()==Ok("1") &&
                std::env::var("NEXA_STORE_DURATION_TEST").as_deref()==Ok("1")).then(Instant::now);
            while left>0 {
                let n=response.read(&mut buf).map_err(|_|"下載中斷，請確認網路後按「續傳」。")?;
                if n==0{return Err("下載中斷，已保留進度。請確認網路後按「續傳」。".into())}
                if n as u64>left{return Err("來源回傳超出預期大小的資料。".into())}
                if start.elapsed()>=Duration::from_millis(400){
                    rate=((done-last) as f64/start.elapsed().as_secs_f64()) as u64;
                    last=done;
                    start=Instant::now();
                }
                self.update(&key,done,rate,false)?;
                f.write_all(&buf[..n]).map_err(io)?;
                done+=n as u64;
                left-=n as u64;
                #[cfg(debug_assertions)]
                if let Some(epoch)=paced {
                    let elapsed=Duration::from_secs_f64((p.bytes-lens[i]-left) as f64/(56.*1024.*1024.));
                    if let Some(delay)=elapsed.checked_sub(epoch.elapsed()){
                        if delay>=Duration::from_millis(10){std::thread::sleep(delay)}
                    }
                }
            }
            f.sync_all().map_err(io)?;
        }
        self.update(&key,done,0,true)?;
        disk::publish(&self.root,o).map_err(|e|{
            if let Some(i)=e.strip_prefix("SHA-256:").and_then(|s|s.parse::<usize>().ok()).filter(|&i|i<o.parts.len()) {
                if let Err(why)=disk::quarantine(&self.root,o,i){
                    return format!("SHA-256 核對失敗，無法隔離。{why}")
                }
                return format!("{} SHA-256 核對失敗，已隔離。按「續傳」重新下載該檔。",o.parts[i].name)
            }
            e
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn capacity_rejects_insufficient_space_and_reports_the_shortfall(){
        let mib=1<<20;
        assert!(space(18*mib,10*mib).is_ok());
        assert!(space(18*mib,10*mib+1).unwrap_err().contains("1 MiB"));
        assert!(space(1,u64::MAX).is_err());
    }
    #[test]
    fn oversized_download_is_refused_before_start(){
        let root=super::super::disk::tests::root();
        let q=Queue::open(&root,root.clone());
        let mut o=super::super::disk::tests::offer();
        o.parts[0].bytes=disk::available(&root).unwrap()+1024*1024*1024;
        assert!(q.add(o).unwrap_err().contains("還差"));
        assert!(q.status().unwrap().is_empty());
        assert!(!root.join("models.json").exists());
    }
    #[test]
    fn offline_catalog_is_complete_and_pinned(){
        let offers=super::super::recommendations().unwrap();
        for o in &offers {
            check(o).unwrap();
            assert_eq!(o.revision.len(),40);
            assert!(o.parts.iter().all(|p|p.name.ends_with(".gguf")));
        }
        let split=offers.iter().find(|o|o.parts.len()==3).unwrap();
        assert_eq!(split.size(),32_897_838_496);
        let mut bad=split.clone();
        bad.parts[1].sha256.clear();
        assert!(check(&bad).is_err());
    }

    fn wait_done(q:&Queue)->Vec<Task>{
        let started=Instant::now();
        while q.data.lock().unwrap().busy {
            assert!(started.elapsed()<Duration::from_secs(90),"queue timed out");
            std::thread::sleep(Duration::from_millis(10));
        }
        q.status().unwrap()
    }

    #[test]
    fn retry_after_sharing_violation_only_restores_the_clear_option(){
        use super::super::disk::tests::{root,stage,offer};
        use std::os::windows::fs::OpenOptionsExt;
        let dir=root();
        let o=offer();
        let key=o.key();
        stage(&dir,&o);
        let paths=disk::prepare(&dir,&o).unwrap();
        let q=Queue::open(&dir,dir.clone());
        q.data.lock().unwrap().busy=true;
        q.add(o.clone()).unwrap();
        q.action(&key,"cancel").unwrap();
        assert!(q.action(&key,"retry").is_err());
        let lock=std::fs::File::options().read(true).share_mode(0).open(&paths[1]).unwrap();
        q.action(&key,"clear").unwrap();
        assert!(q.status().unwrap()[0].cleanup_error.is_some());
        q.action(&key,"retry").unwrap();
        assert!(q.status().unwrap()[0].cleanup_error.is_some());
        drop(lock);
        assert!(q.action(&key,"clear").is_err());
        q.action(&key,"retry").unwrap();
        let t=q.status().unwrap().remove(0);
        assert!(t.cleanup_error.is_none() && !t.cleaning);
        assert_eq!(t.retained_bytes,o.size());
        assert!(paths.iter().all(|p|p.is_file()));
        q.action(&key,"clear").unwrap();
        assert!(paths.iter().all(|p|!p.exists()));
        assert!(q.action(&key,"retry").is_err());
    }

    #[test]
    fn retry_cannot_authorize_an_unknown_fragment(){
        use super::super::disk::tests::{root,stage,offer};
        let dir=root();
        let o=offer();
        let key=o.key();
        stage(&dir,&o);
        let paths=disk::prepare(&dir,&o).unwrap();
        let q=Queue::open(&dir,dir.clone());
        q.data.lock().unwrap().busy=true;
        q.add(o).unwrap();
        q.action(&key,"cancel").unwrap();
        let unknown=paths[0].with_file_name("unrelated.gguf");
        std::fs::write(&unknown,b"unrelated").unwrap();
        q.action(&key,"clear").unwrap();
        for _ in 0..2 {
            q.action(&key,"retry").unwrap();
            assert!(q.status().unwrap()[0].cleanup_error.is_some());
            assert!(q.action(&key,"clear").is_err());
        }
        assert_eq!(std::fs::read(unknown).unwrap(),b"unrelated");
        assert!(paths.iter().all(|p|p.is_file()));
    }

    #[test]
    fn cleanup_requires_cancel_and_separate_intent(){
        use super::super::disk::tests::{root,stage,offer};
        let dir=root();
        let o=offer();
        let key=o.key();
        stage(&dir,&o);
        let q=Queue::open(&dir,dir.clone());
        q.data.lock().unwrap().busy=true;
        q.add(o.clone()).unwrap();
        assert!(q.action(&key,"clear").is_err());
        q.action(&key,"cancel").unwrap();
        assert_eq!(q.status().unwrap()[0].retained_bytes,o.size());
        let q=Queue::open(&dir,dir.clone());
        q.data.lock().unwrap().busy=true;
        assert_eq!(q.status().unwrap()[0].retained_bytes,o.size());
        q.action(&key,"clear").unwrap();
        let task=q.status().unwrap().remove(0);
        assert_eq!(task.retained_bytes,0);
        assert_eq!(task.cleanup_error,None);
        stage(&dir,&o);
        q.add(o.clone()).unwrap();
        q.action(&key,"discard").unwrap();
        let t=q.status().unwrap().remove(0);
        assert_eq!(t.cleanup_error,None);
        assert_eq!(t.retained_bytes,0);
        stage(&dir,&o);
        q.add(o.clone()).unwrap();
        q.work();
        assert_eq!(q.status().unwrap()[0].state,"completed");
        assert!(q.action(&key,"clear").is_err());
        assert!(q.action(&key,"discard").is_err());
        assert!(disk::published(&dir,&o).unwrap().is_some());
    }

    #[test]
    fn queue_persists_and_publishes_complete_shards_in_fifo_order(){
        use super::super::disk::tests::{root,stage,offer};
        let dir=root();
        let a=offer();
        let mut b=a.clone();
        b.repo="example/Other-GGUF".into();
        b.title="Second".into();
        // Different source path, identical contents should be rejected.
        b.parts[0].name=b.parts[0].name.replace("Q4/","Q8/");
        stage(&dir,&a);
        let q=Queue::open(&dir,dir.clone());
        q.data.lock().unwrap().busy=true;
        q.add(a.clone()).unwrap();
        assert!(q.add(b.clone()).is_err());
        let mut data=super::super::disk::tests::shard(1);
        *data.last_mut().unwrap()=42;
        use sha2::{Digest,Sha256};
        b.parts[1].sha256=Sha256::digest(&data).iter().map(|v|format!("{v:02x}")).collect();
        stage(&dir,&b);
        std::fs::write(disk::prepare(&dir,&b).unwrap().last().unwrap(),data).unwrap();
        q.add(b.clone()).unwrap();
        assert_eq!(q.status().unwrap().len(),2);
        let q=Queue::open(&dir,dir.clone());
        assert!(q.status().unwrap().iter().all(|t|t.state=="paused"));
        assert!(!dir.join("models.json").exists());
        q.data.lock().unwrap().busy=true;
        q.action(&a.key(),"resume").unwrap();
        q.action(&b.key(),"resume").unwrap();
        q.work();
        let tasks=wait_done(&q);
        for t in tasks {assert_eq!(t.state,"completed","{:?}",t.error)}
        let index:serde_json::Value=serde_json::from_slice(&std::fs::read(dir.join("models.json")).unwrap()).unwrap();
        assert_eq!(index["models"][0]["repo"],a.repo);
        assert_eq!(index["models"][1]["repo"],b.repo);
        assert_eq!(index["models"][1]["files"].as_array().unwrap().len(),2);
    }

    #[test]
    #[ignore="requires a read-only path to the pinned Qwen3 0.6B Q8_0 file"]
    fn real_file_corruption_is_quarantined(){
        use std::io::{Seek,SeekFrom};
        let source=std::env::var_os("NEXA_STORE_TEST_GGUF").expect("set NEXA_STORE_TEST_GGUF to the pinned test file");
        let root=std::env::current_dir().unwrap().join("target").join(super::super::disk::tests::root().file_name().unwrap());
        let o=super::super::recommendations().unwrap().into_iter().find(|o|o.repo=="Qwen/Qwen3-0.6B-GGUF").unwrap();
        assert_eq!(std::fs::metadata(&source).unwrap().len(),o.size());
        let staging=disk::prepare(&root,&o).unwrap().remove(0);
        assert!(!staging.exists());
        let mut copy=disk::open_stage(&root,&o,0).unwrap();
        let mut input=std::fs::File::open(source).unwrap();
        assert_eq!(std::io::copy(&mut input,&mut *copy).unwrap(),o.size());
        let mut byte=[0u8];
        copy.seek(SeekFrom::End(-1)).unwrap();
        copy.read_exact(&mut byte).unwrap();
        copy.seek(SeekFrom::End(-1)).unwrap();
        copy.write_all(&[byte[0]^1]).unwrap();
        drop(copy);
        let q=Queue::open(&root,root.clone());
        q.add(o.clone()).unwrap();
        let t=wait_done(&q).remove(0);
        assert_eq!(t.state,"error");
        assert!(t.error.as_deref().unwrap().contains("SHA-256"));
        assert!(!staging.exists());
        assert!(!disk::destination(&root,&o).unwrap().exists());
        assert!(!root.join("models.json").exists());
        println!("{} bytes: {}",t.received,t.error.unwrap());
    }
}

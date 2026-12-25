use super::*;
use sha2::{Sha256,Digest};

#[derive(Clone,Serialize,Deserialize)]
pub(super) struct Change {
    pub key:String, kind:String, path:String, before:Option<String>, pub after:Option<String>,
}

fn normalized(s:&str)->String {s.replace('\\',"/").to_lowercase()}

pub(super) fn plan(m:&Shared,t:&Task,ws:&Workspace,data:&serde_json::Value,stop:&Stop)->Result<Vec<Change>> {
    let mut seen=std::collections::HashSet::new();
    let mut list=Vec::new();
    let localized=data["localized"].as_bool().unwrap_or(false);
    let proposals=if localized {crate::patches::changes(m,&t.model,&t.prompt,data,stop)?}
        else {crate::propose::changes(m,&t.model,&t.prompt,data,stop)?};
    if proposals.is_empty(){return Err("模型未提出可套用的修改。請指定檔名、要改的區段及預期內容。".into())}
    if proposals.len()>8{return Err("一次最多可提出八項修改。請將任務拆成較小的批次。".into())}
    for edit in proposals {
        let name=normalized(&edit.path);
        if !seen.insert(name.clone()){return Err("同一個檔案有重複提案，請縮小任務範圍。".into())}
        let before=ws.contents(&edit.path)?;
        let mut after=edit.after;
        verify_view(data,&edit.path,&name,before.as_deref(),localized)?;
        if let Some(old)=&before {
            if let Some(value)=after.as_mut().filter(|_| !localized){
                if old.contains("\r\n") {*value=value.replace("\r\n","\n").replace('\n',"\r\n");}
            }
        }
        if before==after {continue}
        let kind=if after.is_some(){"write"}else{"delete"}.to_owned();
        let key=Sha256::digest(format!("{}:{:?}:{}:{:?}:{:?}",
            t.id,std::time::SystemTime::now(),name,before,after)).iter().map(|byte|format!("{byte:02x}")).collect();
        list.push(Change{key,kind,path:edit.path,before,after});
    }
    if list.is_empty(){return Err("模型提案與目前檔案內容相同。請確認檔名與要變更的內容。".into())}
    Ok(list)
}

fn verify_view(data:&serde_json::Value,path:&str,name:&str,before:Option<&str>,localized:bool)->Result<()> {
    let snapshot=data["originals"].as_object().and_then(|files| files.iter()
        .find(|(key,_)|normalized(key)==name).map(|(_,value)|value));
    if let Some(snapshot)=snapshot {
        if let Some(original)=snapshot.as_str() {
            if before.map(str::as_bytes)!=Some(original.as_bytes()) {
                return Err(format!("{path} 內容已變更，未修改。請重新讀取檔案後再提出修改。"));
            }
        } else if !snapshot.is_null() || before.is_some() {
            return Err(format!("{path} 的原文無法核對，未修改。請重新讀取檔案。"));
        }
    } else if localized && before.is_some() {
        return Err(format!("{path} 缺少完整原文，未修改。請直接指定檔名後重試。"));
    }
    let Some(old)=before else {return Ok(())};
    let excerpt=data["excerpts"].as_array().and_then(|a|a.iter().find(|x|
        normalized(x["path"].as_str().unwrap_or(""))==name));
    if localized && excerpt.is_none() {
        // Localized proposals use the full original and generate their own windows.
        return Ok(());
    }
    let viewed=excerpt.and_then(|e|e["lines"].as_array()).ok_or("指定檔案未經讀取，請直接指定檔名。")?;
    let consistent=if localized {
        let lines:Vec<_>=old.lines().collect();
        viewed.iter().all(|line|{
            let Some((number,text))=line.as_str().and_then(|s|s.split_once(": ")) else {return false};
            number.parse::<usize>().ok().and_then(|n|n.checked_sub(1))
                .and_then(|n|lines.get(n)).is_some_and(|actual|*actual==text)
        })
    } else {
        old.lines().enumerate().map(|(i,s)|format!("{}: {}",i+1,s))
            .eq(viewed.iter().map(|v|v.as_str().unwrap_or("")))
    };
    if !consistent {return Err(format!("{path} 內容已變更或只有部分內容，未修改。請重新讀取或縮小範圍。"))}
    Ok(())
}

fn summarize(t:&mut Task) {
    t.changes=t.journal.len();
    t.created=t.journal.iter().filter(|c|c.before.is_none()).map(|c|c.path.clone()).collect();
}

pub(super) fn decide(g:&mut Inner,mut t:Task,ws:&Workspace,action:&str)->Result<()> {
    if t.binding!=ws.identity()? {return Err("資料夾已變更。".into())}
    if action=="reject" {
        t.state="cancelled".into();t.allow_writes=false;
        t.pending=None;t.queue.clear();
        t.steps.push("已拒絕，未執行其餘提案。".into());
        return g.put(t)
    }
    if action=="allowWrites" {
        if t.mode=="check"{return Err("檢查修正須逐筆確認。".into())}
        if t.pending.as_ref().is_none_or(|p|p.after.is_none()){return Err("刪除必須逐檔確認。".into())}
        t.allow_writes=true;
    }
    loop {
        let change=t.pending.take().ok_or("沒有等待確認的提案。")?;
        // Journal intent before I/O. The restore path compares the live file
        // to both sides to handle an interrupted operation without blind writes.
        // Only the last uncommitted revision may still be on disk. A user
        // writing the same intermediate text later must not be mistaken for it.
        t.write_intent=if let Some(before)=change.before.as_deref().filter(|_| t.journal.iter().any(|old|normalized(&old.path)==normalized(&change.path))){
            Some(ws.revision_of(&change.path,before)?)
        }else{None};
        t.journal.push(change.clone());
        summarize(&mut t);
        t.state="running".into();
        g.put(t.clone())?;
        let stamp=t.write_intent.take();
        if let Err(e)=ws.replace_revision(&change.path,change.before.as_deref(),change.after.as_deref(),stamp.as_deref()){
            t.journal.pop();summarize(&mut t);
            t.state="error".into();t.error=e.clone();t.allow_writes=false;t.queue.clear();
            g.put(t)?;
            return Err(e)
        }
        let verb=if change.after.is_some(){"已寫入"}else{"已確認並刪除"};
        t.steps.push(format!("{verb} {}",change.path));
        if t.queue.is_empty(){
            if t.mode=="check"{
                t.allow_writes=false;
                if let Err(e)=checks::prepare(&mut t,ws){t.state="error".into();t.error=e;}
                break
            }
            t.state="done".into();
            let scope=if t.edit_scope.is_empty(){String::new()}else{format!("{}\n\n",t.edit_scope)};
            t.answer=format!("{scope}已套用 {} 項變更。",t.changes);
            t.allow_writes=false;
            break
        }
        let next=t.queue.remove(0);
        let ask=!t.allow_writes || next.after.is_none();
        t.pending=Some(next);
        if ask{t.state="approval".into();break}
    }
    g.put(t)
}

struct UndoFile<'a> {
    path:&'a str, original:Option<&'a str>, final_text:Option<&'a str>, continuous:bool,
}

fn undo_files(journal:&[Change])->Vec<UndoFile<'_>> {
    let mut files:Vec<UndoFile<'_>>=Vec::new();
    let mut indices=std::collections::HashMap::new();
    for entry in journal.iter().rev() {
        let name=normalized(&entry.path);
        if let Some(&i)=indices.get(&name) {
            let file:&mut UndoFile<'_>=&mut files[i];
            file.continuous &= file.original==entry.after.as_deref();
            file.original=entry.before.as_deref();
        } else {
            indices.insert(name,files.len());
            files.push(UndoFile{path:&entry.path,original:entry.before.as_deref(),
                final_text:entry.after.as_deref(),continuous:true});
        }
    }
    files
}

fn save_undo(g:&mut Inner,t:Task,error:Option<String>)->Result<()> {
    save(&g.db,&t)?;
    if g.current.as_ref().is_some_and(|old|old.id==t.id){g.current=Some(t);}
    error.map_or(Ok(()),Err)
}

pub(super) fn undo(g:&mut Inner,id:&str,confirmed:&[String])->Result<()> {
    if g.active(){return Err("請先結束目前任務。".into())}
    let mut t=history(&g.db)?.into_iter().find(|t|t.id==id).ok_or("無此任務。")?;
    let ws=&g.root.as_ref().ok_or("請先重新選擇原工作資料夾。")?.1;
    if t.journal.is_empty()||t.restored||ws.identity()?!=t.binding{return Err("請確認目前資料夾與原任務相同，且任務尚未還原。".into())}
    if confirmed!=t.created{return Err("請逐一確認還原會移除的新增檔案。".into())}

    t.restored_files.clear();
    t.restore_pending.clear();
    // If the final write never reached disk, bind the retry to the earlier
    // bytes AND their file identity. A completed journal never takes this path.
    let interrupted=t.write_intent.as_deref().zip(t.journal.last()).and_then(|(stamp,last)|{
        let text=last.before.as_deref()?;
        (ws.revision_of(&last.path,text).ok().as_deref()==Some(stamp)).then_some((last,stamp))
    });
    let mut files=undo_files(&t.journal);
    if let (Some(first),Some((last,_)))=(files.first_mut(),interrupted){
        first.final_text=last.before.as_deref();
    }
    let mut ready=Vec::new();
    let mut first_error=None;
    for file in files {
        let result=if file.continuous {ws.contents(file.path)}
            else {Err("任務的變更紀錄不連續，無法安全還原。".into())};
        let error=match result {
            Ok(current) if current.as_deref()==file.original=>{
                t.restored_files.push(file.path.into());
                continue;
            }
            Ok(current) if current.as_deref()==file.final_text=>{
                ready.push(file);
                continue;
            }
            Ok(_)=>format!("{} 在任務後已被修改，停止還原以保留你的變更。",file.path),
            Err(reason)=>format!("{}：{reason}",file.path),
        };
        first_error.get_or_insert_with(||error.clone());
        t.restore_pending.push(error);
    }
    if first_error.is_some() {
        t.restore_pending.extend(ready.iter().map(|file|format!("{}：其他檔案有衝突或無法確認，這次未執行。",file.path)));
        return save_undo(g,t,first_error);
    }

    let mut next=ready.into_iter();
    while let Some(file)=next.next() {
        let stamp=interrupted.filter(|(last,_)|last.path==file.path).map(|(_,stamp)|stamp);
        if let Err(reason)=ws.replace_revision(file.path,file.final_text,file.original,stamp) {
            let error=format!("{}：{reason}",file.path);
            t.restore_pending.push(error.clone());
            t.restore_pending.extend(next.map(|file|format!("{}：前一檔案無法還原，這次未執行。",file.path)));
            return save_undo(g,t,Some(error));
        }
        t.restored_files.push(file.path.into());
    }
    t.restored=true;
    t.steps.push("已還原原始檔案。".into());
    save_undo(g,t,None)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn tmp()->PathBuf{
        use std::sync::atomic::{AtomicUsize,Ordering};
        static NEXT:AtomicUsize=AtomicUsize::new(0);
        let p=std::env::temp_dir().join(format!("agent-{}-{}-{}",std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos(),
            NEXT.fetch_add(1,Ordering::Relaxed)));
        std::fs::create_dir(&p).unwrap();p
    }
    fn edit(path:&str,b:Option<&str>,a:Option<&str>)->Change{
        Change{key:path.into(),kind:if a.is_some(){"write"}else{"delete"}.into(),path:path.into(),before:b.map(String::from),after:a.map(String::from)}
    }
    #[test]
    fn undo_must_not_overwrite_an_intermediate_revision() {
        let root=tmp();
        let agent=Agent::new(tmp());
        agent.select(root.clone()).unwrap();
        let mut g=agent.0.lock().unwrap();
        let mut t:Task=serde_json::from_value(serde_json::json!({"id":"1","prompt":"","root":"","model":"","state":"done","steps":[],"answer":"","error":"","sources":[]})).unwrap();
        t.binding=g.root.as_ref().unwrap().1.identity().unwrap();
        t.journal=vec![edit("a.txt",Some("original"),Some("first")),edit("a.txt",Some("first"),Some("second"))];
        g.put(t).unwrap();
        std::fs::write(root.join("a.txt"),"first").unwrap();
        assert!(undo(&mut g,"1",&[]).is_err());
        assert_eq!(std::fs::read_to_string(root.join("a.txt")).unwrap(),"first");
        std::fs::write(root.join("a.txt"),"second").unwrap();
        undo(&mut g,"1",&[]).unwrap();
        assert_eq!(std::fs::read_to_string(root.join("a.txt")).unwrap(),"original");
    }
    #[test]
    fn interrupted_second_write_requires_the_same_revision() {
        for external in [false,true]{
            let root=tmp();
            let agent=Agent::new(tmp());
            agent.select(root.clone()).unwrap();
            let mut g=agent.0.lock().unwrap();
            let ws=g.root.as_ref().unwrap().1.clone();
            std::fs::write(root.join("a.txt"),"middle").unwrap();
            let mut t:Task=serde_json::from_value(serde_json::json!({"id":"1","prompt":"","root":"","model":"","state":"running","steps":[],"answer":"","error":"","sources":[]})).unwrap();
            t.journal=vec![edit("a.txt",Some("original"),Some("middle")),edit("a.txt",Some("middle"),Some("final"))];
            t.binding=ws.identity().unwrap();
            t.write_intent=Some(ws.revision_of("a.txt","middle").unwrap());
            summarize(&mut t);
            g.put(t).unwrap();
            if external{
                ws.replace("a.txt",Some("middle"),Some("final")).unwrap();
                ws.replace("a.txt",Some("final"),Some("middle")).unwrap();
            }
            let reopened=Agent::new(g.db.parent().unwrap().to_owned());
            reopened.select(root.clone()).unwrap();
            assert_eq!(undo(&mut reopened.0.lock().unwrap(),"1",&[]).is_err(),external);
            assert_eq!(ws.read("a.txt").unwrap(),if external{"middle"}else{"original"});
        }
    }

    #[test]
    fn batch_must_pause_for_delete_and_undo_checks_all_targets() {
        let root=tmp();let agent=Agent::new(tmp());
        agent.select(root.clone()).unwrap();
        let mut g=agent.0.lock().unwrap();
        let ws=g.root.as_ref().unwrap().1.clone();
        std::fs::write(root.join("a.txt"),"old").unwrap();
        std::fs::write(root.join("c.txt"),"remove").unwrap();
        let mut task:Task=serde_json::from_value(serde_json::json!({"id":"1","prompt":"","root":"","model":"","state":"approval","steps":[],"answer":"","error":"","sources":[]})).unwrap();
        task.binding=ws.identity().unwrap();
        task.pending=Some(edit("a.txt",Some("old"),Some("new")));
        task.queue=vec![edit("b.txt",None,Some("new")),edit("c.txt",Some("remove"),None)];
        decide(&mut g,task,&ws,"allowWrites").unwrap();
        let pending=g.current.clone().unwrap();
        assert_eq!(pending.state,"approval");
        assert_eq!(pending.changes,2);
        assert!(decide(&mut g,pending.clone(),&ws,"allowWrites").is_err());
        assert!(root.join("c.txt").exists());
        decide(&mut g,pending,&ws,"approve").unwrap();
        assert!(!root.join("c.txt").exists());
        assert!(undo(&mut g,"1",&[]).is_err());
        std::fs::write(root.join("a.txt"),"later").unwrap();
        let confirmed=["b.txt".into()];
        assert!(undo(&mut g,"1",&confirmed).is_err());
        assert_eq!(ws.read("a.txt").unwrap(),"later");
        assert!(!root.join("c.txt").exists());
        assert!(root.join("b.txt").exists());
        std::fs::write(root.join("a.txt"),"new").unwrap();
        let reopened=Agent::new(g.db.parent().unwrap().to_owned());
        reopened.select(root).unwrap();
        undo(&mut reopened.0.lock().unwrap(),"1",&confirmed).unwrap();
        assert_eq!(ws.read("a.txt").unwrap(),"old");
        assert_eq!(ws.read("c.txt").unwrap(),"remove");
        assert!(ws.contents("b.txt").unwrap().is_none());
    }

    #[test]
    fn undo_can_retry_after_one_file_was_restored_and_the_other_was_busy() {
        use std::os::windows::fs::OpenOptionsExt;

        let root=tmp();
        let data=tmp();
        let agent=Agent::new(data.clone());
        agent.select(root.clone()).unwrap();
        let a=root.join("a.txt");
        let b=root.join("b.txt");
        std::fs::write(&a,"a after").unwrap();
        std::fs::write(&b,"b after").unwrap();
        let mut t:Task=serde_json::from_value(serde_json::json!({
            "id":"1","prompt":"","root":"","model":"","state":"done",
            "steps":[],"answer":"","error":"","sources":[]
        })).unwrap();
        {
            let mut g=agent.0.lock().unwrap();
            t.binding=g.root.as_ref().unwrap().1.identity().unwrap();
            t.journal=vec![edit("a.txt",Some("a before"),Some("a after")),
                edit("b.txt",Some("b before"),Some("b after"))];
            summarize(&mut t);
            g.put(t).unwrap();

            // Allow read-only preflight, but block replacing a.txt.
            let busy=std::fs::File::options().read(true).share_mode(1).open(&a).unwrap();
            assert!(undo(&mut g,"1",&[]).is_err());
            assert_eq!(std::fs::read_to_string(&a).unwrap(),"a after");
            assert_eq!(std::fs::read_to_string(&b).unwrap(),"b before");
            let saved=history(&g.db).unwrap().remove(0);
            assert!(!saved.restored);
            assert_eq!(saved.restored_files,["b.txt"]);
            assert_eq!(saved.restore_pending.len(),1);
            assert!(saved.restore_pending[0].starts_with("a.txt："));
            let current=g.current.as_ref().unwrap();
            assert_eq!(current.restored_files,saved.restored_files);
            assert_eq!(current.restore_pending,saved.restore_pending);
            drop(busy);
        }
        drop(agent);

        let reopened=Agent::new(data);
        reopened.select(root).unwrap();
        let mut g=reopened.0.lock().unwrap();
        undo(&mut g,"1",&[]).expect("解除檔案占用後應可接續還原");
        assert_eq!(std::fs::read_to_string(a).unwrap(),"a before");
        assert_eq!(std::fs::read_to_string(b).unwrap(),"b before");
        let saved=history(&g.db).unwrap().remove(0);
        assert!(saved.restored);
        assert_eq!(saved.restored_files,["b.txt","a.txt"]);
        assert!(saved.restore_pending.is_empty());
    }

    #[test]
    fn undo_handles_journaled_intent_that_never_reached_the_filesystem() {
        let root=tmp();
        let data=tmp();
        let agent=Agent::new(data.clone());
        agent.select(root.clone()).unwrap();
        let existing=root.join("existing.txt");
        let intended_new=root.join("new.txt");
        std::fs::write(&existing,"original").unwrap();
        let mut t:Task=serde_json::from_value(serde_json::json!({
            "id":"1","prompt":"","root":"","model":"","state":"running",
            "steps":[],"answer":"","error":"","sources":[]
        })).unwrap();
        {
            let mut g=agent.0.lock().unwrap();
            t.binding=g.root.as_ref().unwrap().1.identity().unwrap();
            t.journal=vec![edit("existing.txt",Some("original"),Some("updated")),
                edit("new.txt",None,Some("created"))];
            summarize(&mut t);
            g.put(t).unwrap();
        }
        drop(agent);

        let reopened=Agent::new(data);
        reopened.select(root).unwrap();
        let mut g=reopened.0.lock().unwrap();
        undo(&mut g,"1",&["new.txt".into()]).expect("僅有意圖且仍是原狀，應可完成還原");
        assert_eq!(std::fs::read_to_string(existing).unwrap(),"original");
        assert!(!intended_new.exists());
        assert!(history(&g.db).unwrap()[0].restored);
    }

    #[test]
    fn broken_revision_chain_is_detected_before_any_write() {
        let root=tmp();
        let agent=Agent::new(tmp());
        agent.select(root.clone()).unwrap();
        std::fs::write(root.join("a.txt"),"last").unwrap();
        std::fs::write(root.join("b.txt"),"new").unwrap();
        let mut g=agent.0.lock().unwrap();
        let mut t:Task=serde_json::from_value(serde_json::json!({
            "id":"1","prompt":"","root":"","model":"","state":"done",
            "steps":[],"answer":"","error":"","sources":[]
        })).unwrap();
        t.binding=g.root.as_ref().unwrap().1.identity().unwrap();
        t.journal=vec![edit("A.txt",Some("first"),Some("intermediate")),
            edit("a.txt",Some("wrong prior"),Some("last")),edit("b.txt",Some("old"),Some("new"))];
        summarize(&mut t);
        g.put(t).unwrap();
        assert!(undo(&mut g,"1",&[]).unwrap_err().contains("不連續"));
        assert_eq!(std::fs::read_to_string(root.join("a.txt")).unwrap(),"last");
        assert_eq!(std::fs::read_to_string(root.join("b.txt")).unwrap(),"new");
        let saved=history(&g.db).unwrap().remove(0);
        assert_eq!(saved.restore_pending.len(),2);
        assert!(saved.restored_files.is_empty());
    }

    #[test]
    fn localized_proposal_checks_exact_original_and_numbered_excerpt() {
        let data=serde_json::json!({
            "originals":{"Doc.txt":"first\r\nsecond\nthird"},
            "excerpts":[{"path":"Doc.txt","lines":["2: second"]}]
        });
        assert!(verify_view(&data,"Doc.txt","doc.txt",Some("first\r\nsecond\nthird"),true).is_ok());
        assert!(verify_view(&data,"Doc.txt","doc.txt",Some("first\nsecond\nthird"),true).is_err());
        assert!(verify_view(&data,"Doc.txt","doc.txt",None,true).is_err());
        assert!(verify_view(&data,"Doc.txt","doc.txt",Some("first\r\nsecond\nthird"),false).is_err());
        let mut stale=data;
        stale["excerpts"][0]["lines"][0]=serde_json::json!("1: second");
        assert!(verify_view(&stale,"Doc.txt","doc.txt",Some("first\r\nsecond\nthird"),true).is_err());
        stale.as_object_mut().unwrap().remove("excerpts");
        assert!(verify_view(&stale,"Doc.txt","doc.txt",Some("first\r\nsecond\nthird"),true).is_ok());
    }
}

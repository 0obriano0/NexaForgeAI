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
    let proposals=crate::propose::changes(m,&t.model,&t.prompt,data,stop)?;
    if proposals.is_empty()||proposals.len()>8{return Err("沒有可套用的提案或超過單次八項上限。".into())}
    for edit in proposals {
        let name=normalized(&edit.path);
        if !seen.insert(name.clone()){return Err("同一個檔案有重複提案，請縮小任務範圍。".into())}
        let before=ws.contents(&edit.path)?;
        let mut after=edit.after;
        if let Some(old)=&before {
            let excerpt=data["excerpts"].as_array().and_then(|a|a.iter().find(|x|
                normalized(x["path"].as_str().unwrap_or(""))==name));
            let viewed=excerpt.and_then(|e|e["lines"].as_array()).ok_or("指定檔案未經讀取，請直接指定檔名。")?;
            if !old.lines().enumerate().map(|(i,s)|format!("{}: {}",i+1,s)).eq(
                 viewed.iter().map(|v|v.as_str().unwrap_or(""))){
                return Err(format!("{} 內容已變更或只有部分內容，未修改。請縮小範圍。",edit.path))
            }
            if let Some(value)=&mut after{
                if old.contains("\r\n") {*value=value.replace("\r\n","\n").replace('\n',"\r\n");}
            }
        }
        if before==after {continue}
        let kind=if after.is_some(){"write"}else{"delete"}.to_owned();
        let key=Sha256::digest(format!("{}:{:?}:{}:{:?}:{:?}",
            t.id,std::time::SystemTime::now(),name,before,after)).iter().map(|byte|format!("{byte:02x}")).collect();
        list.push(Change{key,kind,path:edit.path,before,after});
    }
    if list.is_empty(){return Err("檔案內容相同，沒有可套用的變更。".into())}
    Ok(list)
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
        t.journal.push(change.clone());
        summarize(&mut t);
        t.state="running".into();
        g.put(t.clone())?;
        if let Err(e)=ws.replace(&change.path,change.before.as_deref(),change.after.as_deref()){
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
            t.answer=format!("已套用 {} 項變更。",t.changes);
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

pub(super) fn undo(g:&mut Inner,id:&str,confirmed:&[String])->Result<()> {
    if g.active(){return Err("請先結束目前任務。".into())}
    let mut t=history(&g.db)?.into_iter().find(|t|t.id==id).ok_or("無此任務。")?;
    let ws=&g.root.as_ref().ok_or("請先重新選擇原工作資料夾。")?.1;
    if t.journal.is_empty()||t.restored||ws.identity()?!=t.binding{return Err("請確認目前資料夾與原任務相同，且任務尚未還原。".into())}
    if confirmed!=t.created{return Err("請逐一確認還原會移除的新增檔案。".into())}
    // A check may propose several revisions of one file. Verify the whole
    // chain before a single write, including user edits between retries.
    let mut paths=std::collections::HashMap::new();
    for c in t.journal.iter().rev() {
        let current=match paths.insert(normalized(&c.path),c.before.clone()){
            Some(expected)=>expected,
            None=>ws.contents(&c.path)?,
        };
        if current!=c.after {
            return Err(format!("{} 在任務後已被修改，停止還原以保留你的變更。",c.path))
        }
    }
    for c in t.journal.iter().rev(){
        if ws.contents(&c.path)?!=c.before {
            ws.replace(&c.path,c.after.as_deref(),c.before.as_deref())?;
        }
    }
    t.restored=true;
    t.steps.push("已還原原始檔案。".into());
    save(&g.db,&t)?;
    if g.current.as_ref().is_some_and(|old|old.id==id){g.current=Some(t);}
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn tmp()->PathBuf{
        let p=std::env::temp_dir().join(format!("agent-{}-{}",std::process::id(),std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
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
}

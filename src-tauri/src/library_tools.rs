use crate::{backup, chat, engines::Shared, operation};
use serde::Serialize;
use std::{fmt::Write as _, fs::OpenOptions, io::Write, path::PathBuf};
use tauri::State;
use tauri_plugin_dialog::{DialogExt,FilePath};

fn db(m:&Shared)->PathBuf {m.db.with_file_name("chats.sqlite3")}

#[derive(Serialize)]
pub struct Backups { files:Vec<String>, warning:Option<String> }

#[tauri::command]
pub async fn backup_list(state:State<'_,Shared>)->Result<Backups,String>{
    operation(state, |m|{
        Ok(Backups {files:backup::list(&db(m))?,warning:m.backup_error.lock().unwrap().clone()})
    }).await
}

#[tauri::command]
pub async fn backup_restore(team:State<'_,crate::team::TeamState>,state:State<'_,Shared>,name:String,confirmed:bool)->Result<String,String>{
    if !confirmed {return Err("請先確認取代對話資料。".into())}
    let team=team.inner().clone();
    operation(state, move|m|{
        let _guard=m.exclusive.try_lock().map_err(|_|"尚有工作執行中，請稍後還原。")?;
        team.restore(&db(m),&name)
    }).await
}

fn markdown(title:&str,rows:&[chat::Message],include_thinking:bool)->String{
    let mut output=format!("# {}\n\n",title.replace(['\n','\r']," "));
    for row in rows {
        let role=if row.role=="user" {"你"}else{"AI"};
        let _=writeln!(output,"## {role}\n");
        if include_thinking && !row.reasoning.is_empty(){
            output.push_str("### 思考\n\n");
            output.push_str(&row.reasoning);
            output.push_str("\n\n### 回答\n\n");
        }
        output.push_str(&row.content);
        output.push_str("\n\n");
        match row.finish.as_str(){
            "length"=>output.push_str("> 已達回覆長度上限\n\n"),
            "cancelled"=>output.push_str("> 已停止生成\n\n"),
            "error"=>output.push_str("> 生成中斷\n\n"),
            _=>()
        }
    }
    output
}

#[tauri::command]
pub async fn chat_export(state:State<'_,Shared>,window:tauri::WebviewWindow,id:i64,include_thinking:bool)->Result<Option<String>,String>{
    operation(state,move|m|{
        let contents={
            let _guard=m.exclusive.try_lock().map_err(|_|"請在生成完成後匯出。")?;
            let file=db(m);
            let node=chat::nodes(&file)?.into_iter().find(|n|n.id==id && n.kind=="chat").ok_or("找不到指定對話。")?;
            markdown(&node.title,&chat::messages(&file,id)?,include_thinking)
        };
        let save=window.dialog().file().set_parent(&window).set_title("匯出對話")
            .set_file_name(format!("NexaForge-{id}.md")).add_filter("Markdown",&["md"]).blocking_save_file();
        let mut path=match save {None=>return Ok(None),Some(FilePath::Path(p))=>p,_=>return Err("請選擇本機資料夾。".into())};
        if path.extension().is_none(){path.set_extension("md");}
        if !path.extension().is_some_and(|e|e.eq_ignore_ascii_case("md"))
            || !crate::hardware::fixed_drives().iter().any(|root|path.starts_with(root))
            || path.file_name().is_none_or(|s|s.to_string_lossy().contains(':')){
            return Err("請選擇本機磁碟的 .md 檔案。".into())
        }
        let mut file=OpenOptions::new().write(true).create_new(true).open(&path).map_err(|e|
            if e.kind()==std::io::ErrorKind::AlreadyExists {"同名檔案已存在，請換一個檔名。".to_string()}
            else {format!("無法建立匯出檔案：{e}")})?;
        file.write_all(contents.as_bytes()).and_then(|_|file.sync_all()).map_err(|e|format!("匯出未完成，檔案可能不完整：{e}"))?;
        Ok(Some(path.to_string_lossy().into_owned()))
    }).await
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn explicit_opt_in_only(){
        let row=chat::Message{id:2,role:"assistant".into(),content:"**正文**\n```js\n42\n```".into(),reasoning:"PRIVATE".into(),finish:"length".into(),sources:vec![],error:None};
        let rows=[row];
        let plain=markdown("標題",&rows,false);
        assert!(!plain.contains("PRIVATE"));
        assert!(plain.contains(&rows[0].content));
        assert!(plain.contains("已達回覆長度上限"));
        assert!(markdown("標題",&rows,true).contains("PRIVATE"));
    }
}

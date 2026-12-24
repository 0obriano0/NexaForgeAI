use crate::{chat,engines::Shared};
use chat::{Node,Message};
use serde::{Deserialize,Serialize};
use serde_json::{Value,json};
use std::{path::PathBuf,sync::atomic::Ordering,time::Instant};
use tauri::{State,ipc::Channel};

#[derive(Deserialize)]
#[serde(rename_all="camelCase")]
pub struct Turn {
    id:i64, question:Option<String>, path:PathBuf, system:String,
    context:u32, limit:u32, layers:Option<u32>, cpu_moe:Option<u32>, #[serde(default)] automatic:bool, thinking:bool,
}

#[derive(Default,Serialize,Deserialize,Clone)]
#[serde(rename_all="lowercase")]
enum Mode { #[default] Auto, Manual, Layers }
fn default_cpu_percent()->u32 {80}

#[derive(Serialize,Deserialize,Clone)]
#[serde(rename_all="camelCase")]
pub struct Preferences {
    model:String, prompt:String, context:u32, limit:u32, hybrid:bool, percent:u32,
    #[serde(default)] moe_mode:Mode,
    #[serde(default="default_cpu_percent")] cpu_percent:u32,
}

fn lock(m:&Shared)->Result<std::sync::MutexGuard<'_,()>,String>{
    m.exclusive.try_lock().map_err(|_|"正在處理其他工作，請稍後再試。".into())
}
fn db(m:&Shared)->PathBuf {m.db.with_file_name("chats.sqlite3")}

fn preferences(db:PathBuf,update:Option<Preferences>)->Result<Option<Preferences>,String>{
    let err=|e|format!("無法存取對話偏好：{e}");
    let conn=rusqlite::Connection::open_with_flags(db,rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE).map_err(err)?;
    conn.execute_batch("CREATE TABLE IF NOT EXISTS preferences(id INTEGER PRIMARY KEY CHECK(id=1),data TEXT NOT NULL)").map_err(err)?;
    if let Some(p)=update {
        if !(512..=65536).contains(&p.context)||p.limit==0||p.limit>=p.context||p.limit>32768 ||
             !(1..=100).contains(&p.cpu_percent)||!(1..=95).contains(&p.percent)||p.prompt.trim().is_empty()||p.prompt.len()>65536 {
            return Err("請檢查系統提示與長度設定，回覆上限必須小於上下文。".into())
        }
        let data=serde_json::to_string(&p).map_err(|e|e.to_string())?;
        conn.execute("INSERT INTO preferences VALUES(1,?1) ON CONFLICT(id) DO UPDATE SET data=excluded.data",[data]).map_err(err)?;
        return Ok(Some(p))
    }
    use rusqlite::OptionalExtension;
    let data:Option<String>=conn.query_row("SELECT data FROM preferences WHERE id=1",[],|r|r.get(0)).optional().map_err(err)?;
    data.map(|s|serde_json::from_str(&s).map_err(|_|"無法讀取對話偏好設定。".to_string())).transpose()
}

#[tauri::command]
pub async fn chat_preferences(state:State<'_,Shared>,update:Option<Preferences>)->Result<Option<Preferences>,String>{
    crate::operation(state,move|m|{let _guard=lock(m)?; preferences(db(m),update)}).await
}
#[tauri::command]
pub async fn chat_nodes(state:State<'_,Shared>)->Result<Vec<Node>,String>{
    crate::operation(state,|m|chat::nodes(&db(m))).await
}
#[tauri::command]
pub async fn chat_put(state:State<'_,Shared>,node:Node)->Result<i64,String>{
    crate::operation(state,move|m|{let _guard=lock(m)?;chat::put(&db(m),node)}).await
}
#[tauri::command]
pub async fn chat_remove(state:State<'_,Shared>,id:i64,confirmed:bool)->Result<(),String>{
    if !confirmed{return Err("請先確認刪除。".into())}
    crate::operation(state,move|m|{let _guard=lock(m)?;chat::remove(&db(m),id)}).await
}
#[tauri::command]
pub async fn chat_search(state:State<'_,Shared>,query:String)->Result<Vec<i64>,String>{
    crate::operation(state,move|m|chat::search(&db(m),&query)).await
}
#[tauri::command]
pub async fn chat_messages(state:State<'_,Shared>,id:i64)->Result<Vec<Message>,String>{
    crate::operation(state,move|m|chat::messages(&db(m),id)).await
}
#[tauri::command]
pub async fn chat_cancel(state:State<'_,Shared>)->Result<(),String>{
    state.cancelled.store(true,Ordering::Release);
    Ok(())
}

fn input(system:&str,history:&[Message],continuing:bool)->Vec<Value>{
    let mut request=vec![json!({"role":"system","content":system})];
    for item in history.iter().filter(|x|!x.content.is_empty()) {
        request.push(json!({"role":item.role,"content":item.content}))
    }
    if continuing {
        // Never include private reasoning, even when a length limit cut off the entire answer.
        if history.last().is_some_and(|last|!last.content.is_empty()){
            request.push(json!({"role":"user","content":"Continue the previous answer exactly where it stopped. Do not repeat the existing text. Keep the same language and format."}))
        }
    }
    request
}

fn generate(m:&Shared,t:Turn,events:Channel<Value>)->Result<String,String>{
    let _guard=m.exclusive.try_lock().map_err(|_|"另一則訊息或模型正在處理，請稍後再試。")?;
    m.cancelled.store(false,Ordering::Release);
    let cancelled=||m.cancelled.load(Ordering::Acquire);
    let file=db(m);
    let continuing=t.question.is_none();
    if t.limit==0||t.limit>=t.context||t.limit>32768||t.system.len()>65536 {return Err("請檢查系統提示及長度設定。".into())}
    let message=chat::begin(&file,t.id,t.question.as_deref())?;
    let _=events.send(json!({"begin":message}));
    let mut buffer=String::new();
    let mut reasoning=false;
    let mut last=Instant::now();
    let flush=|buf:&mut String,thought:bool|->Result<(),String>{
        if !buf.is_empty(){
            if thought{chat::append_reasoning(&file,message,buf)?}else{chat::append(&file,message,buf)?}
            let _=events.send(json!({"delta":buf,"reasoning":thought}));
            buf.clear();
        }
        Ok(())
    };
    let work=||->Result<String,String>{
        let history=chat::messages(&file,t.id)?;
        let request=input(&t.system,&history,continuing);
        let s=m.runtime.status();
        if s.state!="ready"||s.model_path.as_ref()!=Some(&t.path)||s.context!=t.context||s.gpu_layers!=t.layers||m.auto_moe.load(Ordering::Acquire)!=t.automatic||(!t.automatic&&s.cpu_moe!=t.cpu_moe){
            let _=events.send(json!({"phase":if s.pid.is_some(){"正在切換模型或上下文…"}else{"正在驗證並載入模型…"}}));
            if cancelled(){return Ok("cancelled".into())}
            m.start(t.path,s.pid.is_some(),t.context,t.layers,t.cpu_moe,t.automatic)?;
        }
        if cancelled(){return Ok("cancelled".into())}
        // Resume directly in the answer channel. A reasoning-only cutoff retries the
        // original question without feeding any reasoning into the next prompt.
        let thinking=t.thinking && !continuing;
        let _=events.send(json!({"phase":if thinking{"思考中"}else{"正在生成回覆…"}}));
        m.runtime.stream(request,t.limit,thinking,&m.cancelled,|part,thought|{
            if reasoning!=thought {flush(&mut buffer,reasoning)?}
            reasoning=thought;
            buffer.push_str(part);
            if last.elapsed().as_millis()>=40 || buffer.len()>2048 {
                flush(&mut buffer,reasoning)?;
                last=Instant::now()
            }
            Ok(())
        })
    };
    let result=work();
    let result=flush(&mut buffer,reasoning).and(result);
    let result=if cancelled(){Ok("cancelled".to_string())}else{result};
    let reason=result.as_deref().unwrap_or("error");
    chat::finish(&file,message,reason,result.as_ref().err().map(String::as_str))?;
    result
}

#[tauri::command]
pub async fn chat_send(state:State<'_,Shared>,turn:Turn,events:Channel<Value>)->Result<String,String>{
    crate::operation(state,move|m|generate(m,turn,events)).await
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn resume_when_only_reasoning_was_generated(){
        let question=Message{id:1,role:"user".into(),content:"question".into(),reasoning:String::new(),finish:"stop".into(),error:None};
        let response=Message{id:2,role:"assistant".into(),content:String::new(),reasoning:"hidden".into(),finish:"streaming".into(),error:None};
        let request=input("system",&[question,response],true);
        assert_eq!(request,vec![json!({"role":"system","content":"system"}),json!({"role":"user","content":"question"})]);
    }

    #[test]
    fn only_visible_history_is_sent(){
        let m=Message{id:1,role:"assistant".into(),content:"visible".into(),reasoning:"private".into(),finish:"length".into(),error:None};
        let request=input("system",&[m],true);
        assert_eq!(request[1]["content"],"visible");
        assert!(!json!(request).to_string().contains("private"));
        assert_eq!(request.len(),3);
    }
}

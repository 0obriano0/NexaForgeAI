use super::*;
use std::{path::PathBuf, sync::atomic::{AtomicUsize,Ordering}, time::{SystemTime,UNIX_EPOCH}};

fn database_path() -> PathBuf {
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let sequence = COUNTER.fetch_add(1,Ordering::Relaxed);
    std::env::temp_dir().join(format!("nexa-chat-{}-{stamp}-{sequence}",std::process::id())).join("chats.sqlite3")
}

fn database() -> PathBuf {
    let db = database_path();
    init(&db).unwrap();
    db
}

fn node(kind: &str, title: &str, parent: Option<i64>) -> Node {
    Node { id:0, parent, kind:kind.into(), title:title.into(), model:None, prompt:None, thinking:false }
}

#[test]
fn twelve_rounds_continue_and_reopen() {
    let db = database();
    let id = put(&db,node("chat","本機測試",None)).unwrap();
    for i in 0..12 {
        let question = format!("第 {i} 輪？");
        let mid = begin(&db,id,Some(&question)).unwrap();
        append(&db,mid,&format!("第 {i} 輪")).unwrap();
        finish(&db,mid,"length",None).unwrap();
        assert_eq!(begin(&db,id,None).unwrap(),mid);
        append(&db,mid,"完整回覆。\n").unwrap();
        finish(&db,mid,"stop",None).unwrap();
    }
    init(&db).unwrap();
    let history = messages(&db,id).unwrap();
    assert_eq!(history.len(),24);
    for (i, pair) in history.chunks_exact(2).enumerate() {
        assert_eq!(pair[0].content,format!("第 {i} 輪？"));
        assert_eq!(pair[1].content,format!("第 {i} 輪完整回覆。\n"));
        assert_eq!(pair[1].finish,"stop");
    }
    assert!(begin(&db,id,None).is_err());
    assert_eq!(search(&db,"完整回覆").unwrap(),vec![id]);
}

#[test]
fn interruption_cancel_and_engine_error_preserve_text() {
    let db = database();
    let id = put(&db,node("chat","測試",None)).unwrap();
    for reason in ["cancelled","error"] {
        let mid = begin(&db,id,Some("請繼續")).unwrap();
        append(&db,mid,"一部分").unwrap();
        assert!(remove(&db,id).is_err());
        finish(&db,mid,reason,Some("引擎結束")).unwrap();
        assert!(append(&db,mid,"遲到").is_err());
        let history = messages(&db,id).unwrap();
        let last = history.last().unwrap();
        assert_eq!(last.finish,reason);
        assert_eq!(last.content,"一部分");
        assert_eq!(last.error.as_deref(),(reason=="error").then_some("引擎結束"));
    }
    let mid = begin(&db,id,Some("第三次")).unwrap();
    append(&db,mid,"已保存").unwrap();
    init(&db).unwrap();
    let last = messages(&db,id).unwrap().pop().unwrap();
    assert_eq!(last.content,"已保存");
    assert_eq!(last.finish,"error");
    assert!(last.error.is_some());
    assert!(append(&db,mid,"失效的舊片段").is_err());
}

#[test]
fn unavailable_database_is_not_recreated_by_stream_writes() {
    let db = database();
    let id = put(&db,node("chat","磁碟",None)).unwrap();
    let mid = begin(&db,id,Some("測試")).unwrap();
    append(&db,mid,"已寫入").unwrap();
    // Move only this test's closed database to simulate loss of its configured path.
    let offline = db.with_extension("offline");
    std::fs::rename(&db,&offline).unwrap();
    assert!(append(&db,mid,"未寫入").is_err());
    assert!(finish(&db,mid,"stop",None).is_err());
    assert!(!db.exists());
    std::fs::rename(offline,&db).unwrap();
    init(&db).unwrap();
    let last = messages(&db,id).unwrap().pop().unwrap();
    assert_eq!((last.content.as_str(),last.finish.as_str()),("已寫入","error"));
}

#[test]
fn nested_chats_move_and_delete_without_losing_children() {
    let db = database();
    let root = put(&db,node("project","父專案",None)).unwrap();
    let branch = put(&db,node("chat","分支",Some(root))).unwrap();
    let mut leaf_node = node("chat","續談",Some(branch));
    leaf_node.model = Some(r"E:\AI-Models\local.gguf".into());
    leaf_node.prompt = Some("使用台灣用語。".into());
    let leaf = put(&db,leaf_node.clone()).unwrap();
    let mid = begin(&db,leaf,Some("literal 100%_")).unwrap();
    finish(&db,mid,"stop",None).unwrap();
    let mut parent = nodes(&db).unwrap().remove(0);
    parent.parent = Some(leaf);
    assert!(put(&db,parent).is_err());
    assert!(put(&db,node("chat","孤兒",Some(-1))).is_err());
    assert!(messages(&db,root).is_err());
    assert_eq!(search(&db,"%_").unwrap(),vec![leaf]);
    remove(&db,branch).unwrap();
    leaf_node.id = leaf;
    leaf_node.parent = Some(root);
    assert_eq!(nodes(&db).unwrap().pop().unwrap(),leaf_node);
    leaf_node.title = "改名".into();
    leaf_node.parent = None;
    put(&db,leaf_node).unwrap();
    assert_eq!(search(&db,"改名").unwrap(),vec![leaf]);
    remove(&db,leaf).unwrap();
    assert!(search(&db,"100%_").unwrap().is_empty());
    assert_eq!(nodes(&db).unwrap().len(),1);
}

#[test]
fn failure_between_question_and_answer_rolls_back_the_whole_turn() {
    let db = database();
    let id = put(&db,node("chat","交易",None)).unwrap();
    Connection::open(&db).unwrap().execute_batch("CREATE TRIGGER interrupt_turn
        BEFORE INSERT ON messages WHEN NEW.role='assistant' BEGIN SELECT RAISE(ABORT,'test'); END;").unwrap();
    assert!(begin(&db,id,Some("不可留下半輪")).is_err());
    assert!(messages(&db,id).unwrap().is_empty());
}

#[test]
fn concurrent_starts_create_exactly_one_turn() {
    let db = database();
    let id = put(&db,node("chat","並行",None)).unwrap();
    let gate = std::sync::Barrier::new(2);
    let start = || { gate.wait(); begin(&db,id,Some("同時送出")) };
    std::thread::scope(|scope| {
        let other = scope.spawn(&start);
        assert_ne!(start().is_ok(),other.join().unwrap().is_ok());
    });
    assert_eq!(messages(&db,id).unwrap().len(),2);
}

#[test]
fn migrates_v1_and_continues_in_separate_fields() {
    let db = database_path();
    std::fs::create_dir_all(db.parent().unwrap()).unwrap();
    let legacy = Connection::open(&db).unwrap();
    legacy.execute_batch(SCHEMA_V1).unwrap();
    legacy.execute_batch("INSERT INTO nodes(id,kind,title) VALUES (4,'chat','舊對話');
        INSERT INTO messages(id,node,role,content,finish) VALUES
            (7,4,'user','問題','stop'),(8,4,'assistant','原文','length');").unwrap();
    drop(legacy);

    init(&db).unwrap();
    let mut chat = nodes(&db).unwrap().pop().unwrap();
    assert!(!chat.thinking);
    chat.thinking = true;
    put(&db,chat).unwrap();
    let other = put(&db,node("chat","另一個聊天",None)).unwrap();
    let before = messages(&db,4).unwrap();
    assert!(before.iter().all(|m| m.reasoning.is_empty()));
    assert_eq!(begin(&db,4,None).unwrap(),8);
    append_reasoning(&db,8,"片段甲").unwrap();
    append(&db,8,"續文").unwrap();
    finish(&db,8,"length",None).unwrap();
    assert!(append_reasoning(&db,8,"過期片段").is_err());
    assert_eq!(begin(&db,4,None).unwrap(),8);
    append_reasoning(&db,8,"片段乙").unwrap();
    assert!(append_reasoning(&db,7,"錯誤目標").is_err());
    init(&db).unwrap();
    let after = messages(&db,4).unwrap();
    assert_eq!(after.len(),2);
    assert_eq!(before[0],after[0]);
    assert_eq!(after[1].id,8);
    assert_eq!(after[1].content,"原文續文");
    assert_eq!(after[1].reasoning,"片段甲片段乙");
    assert_eq!(after[1].finish,"error");
    let saved = nodes(&db).unwrap();
    assert!(saved.iter().find(|n| n.id == 4).unwrap().thinking);
    assert!(!saved.iter().find(|n| n.id == other).unwrap().thinking);
}

#[test]
fn failed_v2_upgrade_leaves_v1_intact() {
    let db = database_path();
    std::fs::create_dir_all(db.parent().unwrap()).unwrap();
    let conn = Connection::open(&db).unwrap();
    conn.execute_batch(SCHEMA_V1).unwrap();
    // A conflicting pre-existing column forces the second ALTER TABLE to fail.
    conn.execute_batch("ALTER TABLE messages ADD COLUMN reasoning TEXT;
        INSERT INTO nodes(kind,title) VALUES ('chat','保留');").unwrap();
    assert!(init(&db).is_err());
    assert_eq!(conn.pragma_query_value(None,"user_version",|r| r.get::<_,i64>(0)).unwrap(),1);
    assert_eq!(conn.query_row("SELECT count(*) FROM pragma_table_info('nodes') WHERE name='thinking'",[],
        |r| r.get::<_,i64>(0)).unwrap(),0);
    assert_eq!(conn.query_row("SELECT title FROM nodes",[],|r| r.get::<_,String>(0)).unwrap(),"保留");
}

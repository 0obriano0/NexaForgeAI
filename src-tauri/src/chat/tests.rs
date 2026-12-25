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
    assert_eq!(crate::backup::list(&db).unwrap().len(),1);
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

#[test]
fn v2_snapshot_can_be_restored_and_upgraded_with_nonempty_history() {
    let db = database_path();
    std::fs::create_dir_all(db.parent().unwrap()).unwrap();
    let old = Connection::open(&db).unwrap();
    old.execute_batch(SCHEMA_V1).unwrap();
    old.execute_batch(SCHEMA_TO_V2).unwrap();
    old.execute_batch("INSERT INTO nodes(id,kind,title,thinking) VALUES (1,'chat','舊聊天',1);
        INSERT INTO messages(node,role,content,finish,reasoning) VALUES
            (1,'user','問題','stop',''),(1,'assistant','舊回答','stop','舊思考');").unwrap();
    let preferences=r#"{"model":"model.gguf","prompt":"使用繁體中文","context":8192,"limit":2048,"hybrid":false,"percent":25}"#;
    old.execute_batch("CREATE TABLE preferences(id INTEGER PRIMARY KEY CHECK(id=1),data TEXT NOT NULL)").unwrap();
    old.execute("INSERT INTO preferences VALUES(1,?1)",[preferences]).unwrap();
    drop(old);
    init(&db).unwrap();
    let before=crate::backup::list(&db).unwrap().remove(0);
    let legacy=Connection::open(db.parent().unwrap().join("backups").join(&before)).unwrap();
    assert_eq!(legacy.pragma_query_value(None,"user_version",|r| r.get::<_,i64>(0)).unwrap(),2);
    drop(legacy);
    let original=messages(&db,1).unwrap();
    assert_eq!(original[1].reasoning,"舊思考");
    let sources=vec![Source {path:"筆記.md".into(),line:2,text:"原文\n下一行".into()}];
    let reply=begin_with_sources(&db,1,Some("新問題"),&sources).unwrap();
    finish(&db,reply,"length",None).unwrap();
    assert_eq!(begin_with_sources(&db,1,None,&sources).unwrap(),reply);
    finish(&db,reply,"stop",None).unwrap();
    let next=begin(&db,1,Some("分支點")).unwrap();
    finish(&db,next,"stop",None).unwrap();
    let history=messages(&db,1).unwrap();
    let branch=fork(&db,1,history[4].id).unwrap();
    assert_eq!(messages(&db,branch).unwrap()[3].sources,sources);
    let latest=crate::backup::restore(&db,&before).unwrap();
    assert_eq!(messages(&db,1).unwrap(),original);
    let live=Connection::open(&db).unwrap();
    assert_eq!(live.pragma_query_value(None,"user_version",|r| r.get::<_,i64>(0)).unwrap(),3);
    assert_eq!(live.query_row("SELECT data FROM preferences",[],|r| r.get::<_,String>(0)).unwrap(),preferences);
    drop(live);
    crate::backup::restore(&db,&latest).unwrap();
    assert_eq!(messages(&db,branch).unwrap()[3].sources,sources);
}

#[test]
fn upgrade_stops_if_snapshot_cannot_be_created() {
    let db=database_path();
    let folder=db.parent().unwrap();
    std::fs::create_dir_all(folder).unwrap();
    let old=Connection::open(&db).unwrap();
    old.execute_batch(SCHEMA_V1).unwrap();
    old.execute_batch(SCHEMA_TO_V2).unwrap();
    old.execute_batch("INSERT INTO nodes(kind,title) VALUES ('chat','只留舊版');").unwrap();
    std::fs::write(folder.join("backups"),b"fixture blocks backup directory").unwrap();
    assert!(init(&db).is_err());
    assert_eq!(old.pragma_query_value(None,"user_version",|r| r.get::<_,i64>(0)).unwrap(),2);
    assert_eq!(old.query_row("SELECT title FROM nodes",[],|r| r.get::<_,String>(0)).unwrap(),"只留舊版");
    assert_eq!(old.query_row("SELECT count(*) FROM pragma_table_info('messages') WHERE name='sources'",[],
        |r| r.get::<_,i64>(0)).unwrap(),0);
    assert_eq!(put(&db,node("chat","不能寫入",None)).unwrap_err(),UPGRADE_REQUIRED);
    assert_eq!(begin(&db,1,Some("不能寫入")).unwrap_err(),UPGRADE_REQUIRED);
}

#[test]
fn fork_preserves_source_and_copies_only_the_prefix_with_new_ids() {
    let db = database();
    let project = put(&db, node("project", "父專案", None)).unwrap();
    let mut source = node("chat", "原對話", Some(project));
    source.model = Some("model.gguf".into());
    source.prompt = Some("專用提示".into());
    source.thinking = true;
    source.id = put(&db, source.clone()).unwrap();
    let first = begin(&db, source.id, Some("第一題")).unwrap();
    append(&db, first, "部分回覆").unwrap();
    append_reasoning(&db, first, "模型思考").unwrap();
    finish(&db, first, "error", Some("引擎中斷")).unwrap();
    for question in ["重送這題", "後續題目"] {
        let reply = begin(&db, source.id, Some(question)).unwrap();
        append(&db, reply, "原版答案").unwrap();
        finish(&db, reply, "stop", None).unwrap();
    }
    let original = messages(&db, source.id).unwrap();
    let branch = fork(&db, source.id, original[2].id).unwrap();
    let empty = fork(&db, source.id, original[0].id).unwrap();
    assert!(messages(&db, empty).unwrap().is_empty());
    let edited = begin(&db, branch, Some("已編輯的新問題")).unwrap();
    finish(&db, edited, "stop", None).unwrap();

    init(&db).unwrap();
    let all = nodes(&db).unwrap();
    assert_eq!(all.iter().find(|n| n.id == source.id).unwrap(), &source);
    let mut expected = source.clone();
    expected.id = branch;
    expected.title.push_str("（分支）");
    assert_eq!(all.iter().find(|n| n.id == branch).unwrap(), &expected);
    assert_eq!(messages(&db, source.id).unwrap(), original);
    let branched = messages(&db, branch).unwrap();
    assert_eq!(branched.len(), 4);
    for (new, old) in branched[..2].iter().zip(&original) {
        assert_ne!(new.id, old.id);
        let mut expected = old.clone();
        expected.id = new.id;
        assert_eq!(new, &expected);
    }
    assert_eq!(branched[2].content, "已編輯的新問題");
}

#[test]
fn fork_rejects_foreign_non_user_and_streaming_messages() {
    let db = database();
    let source = put(&db, node("chat", "來源", None)).unwrap();
    let foreign = put(&db, node("chat", "其他", None)).unwrap();
    let reply = begin(&db, source, Some("來源訊息")).unwrap();
    let question = messages(&db, source).unwrap()[0].id;
    assert!(fork(&db, source, question).is_err());
    finish(&db, reply, "stop", None).unwrap();
    let foreign_reply = begin(&db, foreign, Some("其他訊息")).unwrap();
    finish(&db, foreign_reply, "stop", None).unwrap();
    assert!(fork(&db, source, messages(&db, foreign).unwrap()[0].id).is_err());
    assert!(fork(&db, source, reply).is_err());
    assert!(fork(&db, source, i64::MAX).is_err());
    assert_eq!(nodes(&db).unwrap().len(), 2);
}

#[test]
fn fork_rolls_back_new_node_and_copied_messages_if_copy_fails() {
    let db = database();
    let source = put(&db, node("chat", "來源", None)).unwrap();
    for question in ["第一題", "分支點"] {
        let reply = begin(&db, source, Some(question)).unwrap();
        finish(&db, reply, "stop", None).unwrap();
    }
    let original = messages(&db, source).unwrap();
    // Fail after the copied question was inserted and the new node exists.
    Connection::open(&db).unwrap().execute_batch(
        "CREATE TRIGGER fail_fork BEFORE INSERT ON messages WHEN NEW.role='assistant'
         BEGIN SELECT RAISE(ABORT,'fixture'); END;",
    ).unwrap();
    assert!(fork(&db, source, original[2].id).is_err());
    assert_eq!(nodes(&db).unwrap().len(), 1);
    assert_eq!(messages(&db, source).unwrap(), original);
    assert_eq!(Connection::open(&db).unwrap().query_row(
        "SELECT count(*) FROM messages", [], |r| r.get::<_, i64>(0),
    ).unwrap(), original.len() as i64);
}

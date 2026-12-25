use super::*;
use std::{fs, path::PathBuf, sync::atomic::{AtomicU64, Ordering}, time::{SystemTime, UNIX_EPOCH}};

fn fixture() -> PathBuf {
    static COUNT:AtomicU64=AtomicU64::new(0);
    let time=SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let dir=std::env::temp_dir().join(format!("nexa-kb-{}-{time}-{}",std::process::id(),COUNT.fetch_add(1,Ordering::Relaxed)));
    fs::create_dir(&dir).unwrap();
    dir
}

#[test]
fn grants_and_updates_remain_isolated_between_bases() {
    let data=fixture();
    let root=fixture();
    let other=fixture();
    let file=root.join("guide.md");
    fs::write(&file,"部署代號：ORCHID\n").unwrap();
    fs::write(root.join("extra.txt"),"additional context").unwrap();
    fs::write(other.join("file.md"),"不同庫的倉庫位置：新竹").unwrap();
    let mut conn=open(&data).unwrap();
    let a=create(&conn,"第一庫").unwrap().id;
    let b=create(&conn,"第二庫").unwrap().id;
    assert_eq!(ingest::import(&mut conn,a,&root,true).unwrap().added,2);
    assert_eq!(ingest::import(&mut conn,b,&other.join("file.md"),false).unwrap().added,1);
    assert!(retrieve(&data,b,"ORCHID").unwrap().is_empty());
    assert_eq!(retrieve(&data,a,"部署代號").unwrap()[0].text,"部署代號：ORCHID\n");
    assert!(retrieve(&data,a,"資料中的海豚游泳速度是多少").unwrap().is_empty());
    assert!(retrieve(&data,a,"部署游泳速度").unwrap().is_empty());
    let old:i64=conn.query_row("SELECT id FROM excerpts WHERE text LIKE '%additional%'",[],|r|r.get(0)).unwrap();
    fs::write(&file,"部署代號：IRIS\n").unwrap();
    fs::write(root.join("new.txt"),"new content").unwrap();
    fs::rename(root.join("extra.txt"),data.join("moved-out.txt")).unwrap();
    fs::write(other.join("ignored.txt"),"同資料夾但未授權").unwrap();
    let r=ingest::refresh(&mut conn,a).unwrap();
    assert_eq!((r.added,r.changed,r.unchanged,r.removed),(1,1,0,1));
    assert_eq!(ingest::refresh(&mut conn,b).unwrap().unchanged,1);
    assert!(retrieve(&data,a,"ORCHID").unwrap().is_empty());
    assert!(retrieve(&data,b,"未授權").unwrap().is_empty());
    assert!(retrieve(&data,a,"IRIS").unwrap()[0].text.contains("IRIS"));
    assert_eq!(conn.query_row("SELECT count(*) FROM excerpts WHERE id=?1 AND text LIKE '%additional%'",[old],|r|r.get::<_,i64>(0)).unwrap(),0);
    assert_eq!(list(&conn).unwrap().iter().map(|b|b.files).collect::<Vec<_>>(),[2,1]);
}

#[test]
fn unchanged_files_keep_index_and_inaccessible_sources_keep_last_snapshot() {
    let data=fixture();
    let root=fixture();
    let file=root.join("file.md");
    fs::write(&file,"倉庫代號 BERYL").unwrap();
    let mut conn=open(&data).unwrap();
    let base=create(&conn,"庫").unwrap().id;
    ingest::import(&mut conn,base,&file,false).unwrap();
    let marker:i64=conn.query_row("SELECT id FROM excerpts",[],|r|r.get(0)).unwrap();
    assert_eq!(ingest::refresh(&mut conn,base).unwrap().unchanged,1);
    assert_eq!(conn.query_row("SELECT id FROM excerpts",[],|r|r.get::<_,i64>(0)).unwrap(),marker);
    fs::write(&file,[255,0,0]).unwrap();
    let r=ingest::refresh(&mut conn,base).unwrap();
    assert_eq!(r.removed,0);
    assert!(!r.warnings.is_empty());
    assert!(!retrieve(&data,base,"BERYL").unwrap().is_empty());
    fs::rename(&root,root.with_extension("old")).unwrap();
    fs::create_dir(&root).unwrap();
    fs::write(&file,"外來資料 NEWROOT").unwrap();
    assert!(!ingest::refresh(&mut conn,base).unwrap().warnings.is_empty());
    assert!(retrieve(&data,base,"NEWROOT").unwrap().is_empty());
    assert!(!retrieve(&data,base,"BERYL").unwrap().is_empty());
}

#[test]
fn excerpts_are_verbatim_bounded_and_keep_original_line_numbers() {
    let data=fixture();
    let root=fixture();
    let file=root.join("file.md");
    let text=format!("{}\n{}\n{}", "序".repeat(420), format!("release marker {}", "說".repeat(630)),
        format!("release marker {}", "明".repeat(700)));
    fs::write(&file,&text).unwrap();
    let mut conn=open(&data).unwrap();
    let base=create(&conn,"索引限制").unwrap().id;
    ingest::import(&mut conn,base,&file,false).unwrap();
    let hits=retrieve(&data,base,"release marker").unwrap();
    assert!(!hits.is_empty() && hits.len()<=3);
    assert_eq!(hits[0].line,2);
    assert!(hits.iter().all(|hit|hit.path=="file.md" && text.contains(&hit.text) && hit.text.chars().count()<=800));
    assert!(hits.iter().map(|hit|hit.text.chars().count()).sum::<usize>()<=1600);
}

#[test]
fn blocks_sensitive_path_and_does_not_index_private_keys() {
    let data=fixture();
    let root=fixture();
    fs::create_dir(root.join(".git")).unwrap();
    fs::write(root.join(".git/config.txt"),"LEAKTEST").unwrap();
    fs::write(root.join("secret.txt"),"LEAKTEST").unwrap();
    fs::write(root.join("notes.md"),"-----BEGIN OPENSSH PRIVATE KEY-----\nLEAKTEST").unwrap();
    let mut conn=open(&data).unwrap();
    let base=create(&conn,"安全").unwrap().id;
    assert!(ingest::import(&mut conn,base,&root.join(".git"),true).is_err());
    assert!(ingest::import(&mut conn,base,&root.join("secret.txt"),false).is_err());
    let r=ingest::import(&mut conn,base,&root,true).unwrap();
    assert_eq!(r.added,0);
    assert!(!r.warnings.is_empty());
    assert!(retrieve(&data,base,"LEAKTEST").unwrap().is_empty());
}

#[test]
fn refresh_rejects_untrusted_relative_paths_in_stored_grants_and_documents() {
    let data=fixture();
    let root=fixture();
    let outside=fixture();
    let file=root.join("file.md");
    fs::write(&file,"已授權 SNAPSHOT").unwrap();
    fs::write(outside.join("foreign.md"),"外部資料 OUTSIDEONLY").unwrap();
    fs::create_dir(root.join("nested")).unwrap();
    fs::write(root.join("nested/other.md"),"單檔以外 SIBLINGONLY").unwrap();
    let mut conn=open(&data).unwrap();
    let single=create(&conn,"單檔").unwrap().id;
    ingest::import(&mut conn,single,&file,false).unwrap();
    for invalid in [outside.join("foreign.md").to_string_lossy().into_owned(),
        "../not-present.md".into(), "nested/other.md".into()] {
        conn.execute("UPDATE grants SET file=?1 WHERE base=?2",rusqlite::params![invalid,single]).unwrap();
        let report=ingest::refresh(&mut conn,single).unwrap();
        assert!(!report.warnings.is_empty());
        assert_eq!((report.added,report.changed,report.removed),(0,0,0));
        assert!(retrieve(&data,single,"OUTSIDEONLY").unwrap().is_empty());
        assert!(retrieve(&data,single,"SIBLINGONLY").unwrap().is_empty());
        assert!(!retrieve(&data,single,"SNAPSHOT").unwrap().is_empty());
    }

    let folder=create(&conn,"資料夾").unwrap().id;
    ingest::import(&mut conn,folder,&root,true).unwrap();
    fs::rename(&file,data.join("moved.md")).unwrap();
    for invalid in [outside.join("absent.md").to_string_lossy().into_owned(),"../absent.md".into()] {
        conn.execute("UPDATE documents SET rel=?1 WHERE grant_id IN (SELECT id FROM grants WHERE base=?2)
            AND rel NOT LIKE 'nested/%'",rusqlite::params![invalid,folder]).unwrap();
        let report=ingest::refresh(&mut conn,folder).unwrap();
        assert!(!report.warnings.is_empty());
        assert_eq!(report.removed,0);
        assert!(!retrieve(&data,folder,"SNAPSHOT").unwrap().is_empty());
    }
}

#[test]
#[ignore = "需允許在隔離測試資料夾建立 Windows 符號連結和硬連結"]
fn linked_sources_never_enter_the_index() {
    let data=fixture();
    let root=fixture();
    let outside=fixture();
    fs::write(outside.join("target.txt"),"CANTINDEX").unwrap();
    fs::hard_link(outside.join("target.txt"),root.join("hard.txt")).unwrap();
    std::os::windows::fs::symlink_dir(&outside,root.join("nested")).unwrap();
    std::os::windows::fs::symlink_file(outside.join("target.txt"),root.join("alias.txt")).unwrap();
    let mut conn=open(&data).unwrap();
    let base=create(&conn,"連結").unwrap().id;
    let report=ingest::import(&mut conn,base,&root,true).unwrap();
    assert_eq!(report.added,0);
    assert!(!report.warnings.is_empty());
    assert!(ingest::import(&mut conn,base,&root.join("nested"),true).is_err());
    assert!(retrieve(&data,base,"CANTINDEX").unwrap().is_empty());
}

#[test]
#[ignore = "需允許在隔離測試資料夾建立 Windows 目錄符號連結"]
fn refresh_preserves_snapshot_when_an_indexed_parent_becomes_a_link() {
    let data=fixture();
    let root=fixture();
    let outside=fixture();
    let nested=root.join("nested");
    fs::create_dir(&nested).unwrap();
    fs::write(nested.join("file.md"),"原始 SNAPSHOT").unwrap();
    fs::write(root.join("deleted.md"),"確定已刪除 GONEFILE").unwrap();
    fs::write(outside.join("file.md"),"外部 EXTERNAL").unwrap();
    let mut conn=open(&data).unwrap();
    let base=create(&conn,"連結替換").unwrap().id;
    assert_eq!(ingest::import(&mut conn,base,&root,true).unwrap().added,2);
    fs::rename(&nested,data.join("original")).unwrap();
    std::os::windows::fs::symlink_dir(outside,&nested).unwrap();
    fs::rename(root.join("deleted.md"),data.join("no-longer-present.md")).unwrap();
    let ws=crate::workspace::Workspace::open(&root).unwrap();
    assert!(ws.probe_file("nested/absent.md").is_err());
    let report=ingest::refresh(&mut conn,base).unwrap();
    assert_eq!((report.changed,report.removed),(0,1));
    assert!(!report.warnings.is_empty());
    assert!(!retrieve(&data,base,"SNAPSHOT").unwrap().is_empty());
    assert!(retrieve(&data,base,"EXTERNAL").unwrap().is_empty());
    assert!(retrieve(&data,base,"GONEFILE").unwrap().is_empty());
}

#[test]
fn refresh_warns_and_preserves_unseen_index_when_listing_hits_its_limit() {
    let data=fixture();
    let root=fixture();
    let old=root.join("file.md");
    fs::write(&old,"舊索引 RETAINED").unwrap();
    let mut conn=open(&data).unwrap();
    let base=create(&conn,"超量").unwrap().id;
    assert_eq!(ingest::import(&mut conn,base,&root,true).unwrap().added,1);
    fs::rename(old,data.join("outside.md")).unwrap();
    for i in 0..257 {
        fs::write(root.join(format!("new-{i:03}.md")),b"").unwrap();
    }

    let report=ingest::refresh(&mut conn,base).unwrap();
    assert_eq!(report.removed,0);
    assert!(report.warnings.iter().any(|warning| warning.contains("超過掃描上限")));
    assert!(!retrieve(&data,base,"RETAINED").unwrap().is_empty());
}

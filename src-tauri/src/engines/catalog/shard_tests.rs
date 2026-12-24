use super::*;
use serde_json::json;

fn string(buf: &mut Vec<u8>, text: &str) {
    buf.extend((text.len() as u64).to_le_bytes());
    buf.extend(text.as_bytes());
}

// Match the metadata-only first shard used by Qwen4. Small synthetic tensors
// make it possible to exercise corruption without touching a shared model.
fn shard(index: u16, name: &str) -> Vec<u8> {
    let mut buf = b"GGUF".to_vec();
    buf.extend(3u32.to_le_bytes());
    buf.extend(u64::from(index != 0).to_le_bytes());
    buf.extend(4u64.to_le_bytes());
    for (key,value) in [("split.no",index),("split.count",3)] {
        string(&mut buf,key);
        buf.extend(2u32.to_le_bytes());
        buf.extend(value.to_le_bytes());
    }
    string(&mut buf,"split.tensors.count");
    buf.extend(5u32.to_le_bytes());
    buf.extend(2i32.to_le_bytes());
    string(&mut buf,"general.name");
    buf.extend(8u32.to_le_bytes());
    string(&mut buf,name);
    if index != 0 {
        string(&mut buf,&format!("blk.{index}.weight"));
        buf.extend(1u32.to_le_bytes());
        buf.extend(8u64.to_le_bytes());
        buf.extend(0u32.to_le_bytes());
        buf.extend(0u64.to_le_bytes());
    }
    buf.resize(buf.len().next_multiple_of(32),0);
    if index != 0 {buf.extend([0;32])}
    buf
}

#[test]
fn missing_mixed_truncated_and_corrupt_shards_are_named() {
    let root = std::env::temp_dir().join(format!("nexa-shards-{}-{}",std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
    fs::create_dir(&root).unwrap();
    let part = |i:u16| format!("test-{i:05}-of-00003.gguf");
    let first = root.join(part(1));
    let second = root.join(part(2));
    let files:Vec<_> = (1..=3).map(|i|{
        let data=shard(i-1,"same");
        if i!=2 {fs::write(root.join(part(i)),&data).unwrap()}
        json!({"path":part(i),"role":"model","sizeBytes":data.len(),
            "sha256":Sha256::digest(&data).iter().map(|x|format!("{x:02x}")).collect::<String>()})
    }).collect();
    let mut entry=json!({"category":"llm","format":"gguf","name":"split","files":files});
    let check=|msg:String,kind:&str|{
        println!("{msg}");
        assert!(msg.contains(&part(2)) && msg.contains(kind));
    };
    let fail=||listed(&root,&entry).err().unwrap();
    check(fail(),"找不到");
    fs::write(&second,b"GGUF").unwrap();
    check(fail(),"大小");
    fs::write(&second,shard(1,"else")).unwrap();
    check(fail(),"其他組");
    fs::write(&second,shard(2,"same")).unwrap();
    check(fail(),"編號");
    fs::write(&second,shard(1,"same")).unwrap();
    check(inspect(&second).err().unwrap(),"第一片");
    let mut manual=inspect(&first).unwrap();
    baseline(&mut manual).unwrap();
    let m=listed(&root,&entry).unwrap();
    assert_eq!(m.parts.len(),3);
    assert_eq!(m.size_bytes,m.parts.iter().map(|p|p.size_bytes).sum::<u64>());
    assert!(verify(&m,16.).is_ok());
    let mut changed=shard(1,"same");
    *changed.last_mut().unwrap()=1;
    fs::write(&second,changed).unwrap();
    check(verify(&m,16.).unwrap_err(),"SHA-256");
    check(verify(&manual,16.).unwrap_err(),"SHA-256");
    entry["files"][1]["sha256"]=json!("");
    check(listed(&root,&entry).err().unwrap(),"SHA-256");
}

//! Bounded metadata and tensor directory reader. Never allocate for tensor data.
use std::io::{self, Read, BufRead};
use std::collections::HashSet;

#[derive(Default)]
pub(super) struct Info {
    pub arch:String, pub name:String, pub layers:Option<u32>, pub thinking:bool, pub moe:bool,
    pub index:Option<u32>, pub count:Option<u32>, pub total:Option<u32>,
    pub tensors:u64, pub lazy:u64, pub experts:u64
}

fn number<const N:usize>(r:&mut impl Read)->Option<[u8;N]>{
    let mut bytes=[0;N];r.read_exact(&mut bytes).ok()?;Some(bytes)
}
fn uint(r:&mut impl Read)->Option<u64>{Some(u64::from_le_bytes(number(r)?))}
fn word(r:&mut impl Read)->Option<u32>{Some(u32::from_le_bytes(number(r)?))}
fn string(r:&mut impl Read)->Option<String>{
    let len=uint(r)?;
    if len>1024*1024{return None}
    let mut bytes=vec![0;len as usize];r.read_exact(&mut bytes).ok()?;
    String::from_utf8(bytes).ok()
}
fn skip(r:&mut impl BufRead, ty:u32, count:u64)->Option<()>{
    if count>2_000_000{return None}
    let width=match ty{
        0|1|7=>1,2|3=>2,4..=6=>4,10..=12=>8,
        8=>{
            for _ in 0..count{
                let mut left=uint(r)?;
                while left!=0{
                    let take=left.min(r.fill_buf().ok()?.len() as u64);
                    if take==0{return None}
                    r.consume(take as usize);left-=take;
                }
            }
            return Some(())
        }
        _=>return None,
    };
    let bytes=count*width;
    (io::copy(&mut r.take(bytes),&mut io::sink()).ok()?==bytes).then_some(())
}
// Reject truncated tensors even on first import without a manifest. Unknown
// quantizations still get offset bounds and the manifest integrity checks.
fn tensor_bytes(kind:u32, elements:u64)->Option<u64>{
    let (block,bytes)=match kind{
        0=>(1,4), 1|30=>(1,2), 2|20=>(32,18), 3=>(32,20),
        6=>(32,22), 7=>(32,24), 8=>(32,34), 10=>(256,84),
        11=>(256,110), 12=>(256,144), 13=>(256,176), 14=>(256,210),
        _=>return Some(1)
    };
    if elements%block!=0{return None}
    (elements/block).checked_mul(bytes)
}
pub(super) fn read(input:impl Read,size:u64,names:&mut HashSet<String>)->Option<Info>{
    const LIMIT:u64=64*1024*1024;
    let mut r=io::BufReader::new(input.take(LIMIT));
    let _magic=uint(&mut r)?;
    let mut info=Info{tensors:uint(&mut r)?,..Default::default()};
    let fields=uint(&mut r)?;
    if fields>8192||info.tensors>200_000{return None}
    let mut alignment=32u64;
    let mut keys=HashSet::new();
    for _ in 0..fields{
        let key=string(&mut r)?;
        if key.len()>4096||!keys.insert(key.clone()){return None}
        let ty=word(&mut r)?;
        match key.as_str(){
            "general.architecture" if ty==8=>info.arch=string(&mut r)?,
            "general.name" if ty==8=>info.name=string(&mut r)?,
            "general.alignment" if ty==4=>alignment=word(&mut r)? as u64,
            "tokenizer.chat_template" if ty==8=>info.thinking=string(&mut r)?.contains("enable_thinking"),
            "split.no"|"split.count"|"split.tensors.count"=>{
                let n=match ty{2=>u16::from_le_bytes(number(&mut r)?) as u32,4|5=>word(&mut r)?,_=>return None};
                let slot=match key.as_str(){"split.no"=>&mut info.index,"split.count"=>&mut info.count,_=>&mut info.total};
                *slot=Some(n);
            }
            k if ty==4 && k==format!("{}.block_count",info.arch)=>{
                let n=word(&mut r)?;info.layers=(1..=1024).contains(&n).then_some(n);
            }
            k if ty==4 && k==format!("{}.expert_count",info.arch)=>info.moe=word(&mut r)?>1,
            _=>{
                let (item,n)=if ty==9{(word(&mut r)?,uint(&mut r)?)}else{(ty,1)};
                skip(&mut r,item,n)?;
            }
        }
    }
    info.moe|=info.arch.contains("moe");
    if !alignment.is_power_of_two()||alignment>65536{return None}
    if names.len().checked_add(info.tensors as usize)?>200_000{return None}
    let mut offsets=Vec::new();
    for _ in 0..info.tensors{
        let name=string(&mut r)?;
        if name.is_empty()||name.len()>256||!names.insert(name.clone()){return None}
        let dims=word(&mut r)?;
        if !(1..=4).contains(&dims){return None}
        let mut elements=1u64;
        for _ in 0..dims{elements=elements.checked_mul(uint(&mut r)?)?}
        let kind=word(&mut r)?;
        let off=uint(&mut r)?;
        if off%alignment!=0||elements==0{return None}
        // IQ4_NL: 18 bytes per 32 elements. Only discount a measured, matching PLE table.
        let ple=if name=="per_layer_token_embd.weight" && kind==20 && elements%32==0 {
                elements/32*18
        }else{0};
        offsets.push((off,tensor_bytes(kind,elements)?,ple,name.starts_with("blk.") && name.ends_with("_exps.weight")));
    }
    let end=LIMIT-r.get_ref().limit()-r.buffer().len() as u64;
    let mut next=size.checked_sub(end.next_multiple_of(alignment))?;
    offsets.sort_unstable();
    for (off,bytes,ple,expert) in offsets.into_iter().rev(){
        if off>=next || bytes>next-off{return None}
        if ple!=0&&ple<=next-off{info.lazy=ple}
        if expert{info.experts+=next-off}
        next=off;
    }
    Some(info)
}

use super::{local::{self, Dirs, Identity, Result}, reserve, stopped, Item};
use reqwest::{blocking::Client, header::{HeaderMap, ACCEPT_ENCODING, CONTENT_ENCODING, CONTENT_LENGTH,
    CONTENT_RANGE, RANGE}, redirect::Policy, StatusCode, Url};
use sha2::{Digest, Sha256};
use std::{fs::File, io::{Read, Seek, SeekFrom, Write}, path::{Path, PathBuf},
    sync::atomic::AtomicBool, time::Duration};

fn host(url:&Url, package:bool)->bool {
    if url.scheme()!="https" || url.port_or_known_default()!=Some(443)
        || !url.username().is_empty() || url.password().is_some() || url.fragment().is_some() {return false;}
    if package {
        matches!(url.host_str(),Some("github.com"|"release-assets.githubusercontent.com"|
            "objects.githubusercontent.com"|"github-releases.githubusercontent.com"))
    } else {
        matches!(url.host_str(),Some("huggingface.co"|"cas-bridge.xethub.hf.co"|"cas-bridge.xethub-eu.hf.co"|
            "cdn-lfs.hf.co"|"cdn-lfs.huggingface.co"|"cdn-lfs-us-1.hf.co"|"cdn-lfs-eu-1.hf.co"|
            "us.aws.cdn.hf.co"|"us.gcp.cdn.hf.co"|"eu.aws.cdn.hf.co"))
    }
}

pub(super) fn source(item:&Item)->Result<Url> {
    let invalid=||format!("{} 的來源不是允許的 HTTPS 固定版本。",item.id);
    let url=Url::parse(&item.url).map_err(|_|invalid())?;
    if !host(&url,item.package()) || url.query().is_some() {return Err(invalid());}
    let segments:Vec<_>=url.path_segments().ok_or_else(invalid)?.collect();
    let valid=if item.package() {
        match segments.as_slice() {
            [owner,repo,"releases","download",tag,file] => url.host_str()==Some("github.com")
                && owner.eq_ignore_ascii_case("Comfy-Org") && *repo=="ComfyUI"
                && tag.strip_prefix('v').is_some_and(|v| v.split('.').count()==3 &&
                    v.split('.').all(|p| !p.is_empty() && p.bytes().all(|b|b.is_ascii_digit())))
                && *file==item.path,
            _=>false,
        }
    } else {
        url.host_str()==Some("huggingface.co") && segments.len()>=5
            && segments[0].eq_ignore_ascii_case("Comfy-Org") && segments[2]=="resolve"
            && segments[3].len()==40 && segments[3].bytes().all(|b|b.is_ascii_hexdigit())
            && segments.iter().all(|s| local::valid_component(s) && !s.contains('%'))
            && segments.last().is_some_and(|s| item.path.rsplit('/').next()==Some(s))
    };
    if !valid {return Err(invalid());}
    Ok(url)
}

fn check_response(code:StatusCode,headers:&HeaderMap,offset:u64,total:u64)->Result<()> {
    if offset>=total || headers.get(CONTENT_ENCODING).is_some_and(|v| !v.as_bytes().eq_ignore_ascii_case(b"identity")) {
        return Err("下載回應的編碼或長度不符。".into());
    }
    if headers.get_all(CONTENT_LENGTH).iter().any(|v| v.to_str().ok().and_then(|s|s.parse::<u64>().ok())!=Some(total-offset)) {
        return Err("下載回應長度與發行清單不符。".into());
    }
    if code==StatusCode::PARTIAL_CONTENT {
        let expected=format!("bytes {offset}-{}/{total}",total-1);
        let mut ranges=headers.get_all(CONTENT_RANGE).iter();
        if ranges.next().and_then(|v|v.to_str().ok())==Some(expected.as_str()) && ranges.next().is_none() {return Ok(());}
    } else if offset==0 && code==StatusCode::OK && !headers.contains_key(CONTENT_RANGE) {return Ok(());}
    Err(format!("伺服器回應 HTTP {}，或續傳的起點、終點與總大小不符。",code.as_u16()))
}

pub(super) fn verify(file:&mut File,item:&Item,cancel:&AtomicBool)->Result<()> {
    let incorrect=||format!("{} 的大小或 SHA-256 不符，檔案未使用。",item.id);
    if file.metadata().map_err(local::ioerr)?.len()!=item.size {return Err(incorrect());}
    file.rewind().map_err(local::ioerr)?;
    let mut hash=Sha256::new();
    let mut buf=vec![0u8;1024*1024];
    loop {
        stopped(cancel)?;
        let n=file.read(&mut buf).map_err(local::ioerr)?;
        if n==0 {break;}
        hash.update(&buf[..n]);
    }
    let digest:String=hash.finalize().iter().map(|b|format!("{b:02x}")).collect();
    if !digest.eq_ignore_ascii_case(&item.sha256) {return Err(incorrect());}
    Ok(())
}

fn stage_paths(dir:&Path,item:&Item)->(PathBuf,PathBuf) {
    let id=item.sha256.to_ascii_lowercase();
    (dir.join(format!("{id}.partial")),dir.join(format!("{id}.owner")))
}

fn check_owner(dirs:&mut Dirs, owner:&Path, file:&File)->Result<()> {
    let marker=dirs.file(owner,false)?.ok_or("暫存檔缺少建立紀錄，已停止續傳。")?;
    let saved:Identity=serde_json::from_reader(marker.take(4096)).map_err(|_|"下載暫存檔的建立紀錄無效。")?;
    if !saved.same_file(&local::identity(file)?) {return Err("暫存檔已被取代，已停止續傳。".into());}
    Ok(())
}

pub(super) fn remaining(dir:&Path,item:&Item)->Result<u64> {
    let (part,owner)=stage_paths(dir,item);
    let mut dirs=Dirs::default();
    let Some(file)=dirs.file(&part,false)? else {return Ok(item.size)};
    check_owner(&mut dirs,&owner,&file)?;
    item.size.checked_sub(file.metadata().map_err(local::ioerr)?.len()).ok_or_else(|| "下載暫存檔超過清單大小。".into())
}

pub(super) fn obtain(item:&Item,target:&Path,dir:&Path,cancel:&AtomicBool,progress:&dyn Fn(u64))->Result<File> {
    let mut dirs=Dirs::default();
    if let Some(mut existing)=dirs.file(target,false)? {
        verify(&mut existing,item,cancel)?;
        progress(item.size);
        return Ok(existing);
    }
    dirs.walk(dir,true)?;
    dirs.walk(target.parent().ok_or("缺少模型目的目錄。")?,true)?;
    let (part,owner)=stage_paths(dir,item);
    let mut file=if let Some(existing)=dirs.file(&part,false)? {
        check_owner(&mut dirs,&owner,&existing)?;
        drop(existing);
        let file=local::open_part(&part)?;
        check_owner(&mut dirs,&owner,&file)?;
        file
    } else {
        if dirs.file(&owner,false)?.is_some() {
            return Err("下載暫存位置有無法比對的建立紀錄，已保留檔案。".into());
        }
        let file=local::new_file(&part)?;
        let mut marker=local::new_file(&owner)?;
        serde_json::to_writer(&mut marker,&local::identity(&file)?).map_err(|_|"無法保存下載建立紀錄。")?;
        marker.sync_all().map_err(local::ioerr)?;
        file
    };
    let offset=file.metadata().map_err(local::ioerr)?.len();
    if offset>item.size {return Err("下載暫存檔超過清單大小。".into());}
    if offset<item.size {
        reserve(target,item.size-offset)?;
        let package=item.package();
        let client=Client::builder().no_proxy().referer(false).no_gzip().no_deflate().no_zstd().no_brotli()
            .connect_timeout(Duration::from_secs(8)).timeout(Duration::from_secs(30))
            .redirect(Policy::custom(move |r| {
                if r.previous().len()<6 && host(r.url(),package) {r.follow()} else {r.error("未允許的轉址")}
            })).build().map_err(|_|"無法建立安全下載連線。")?;
        let mut request=client.get(source(item)?).header(ACCEPT_ENCODING,"identity").header("User-Agent","NexaForgeAI-Studio");
        if offset>0 {request=request.header(RANGE,format!("bytes={offset}-"));}
        stopped(cancel)?;
        let mut response=request.send().map_err(|_|"下載連線失敗或轉址不允許，可重新安裝以續傳。")?;
        check_response(response.status(),response.headers(),offset,item.size)?;
        file.seek(SeekFrom::Start(offset)).map_err(local::ioerr)?;
        let mut received=offset;
        let mut buf=vec![0u8;1024*1024];
        let outcome=(|| -> Result<()> {
            while received<item.size {
                stopped(cancel)?;
                let cap=(item.size-received).min(buf.len() as u64) as usize;
                let n=response.read(&mut buf[..cap]).map_err(|_|"下載中斷，可重新安裝以續傳。")?;
                if n==0 {return Err("下載尚未完成，可重新安裝以續傳。".into());}
                reserve(target,n as u64)?;
                file.write_all(&buf[..n]).map_err(local::ioerr)?;
                received+=n as u64;
                progress(received);
            }
            if response.read(&mut buf[..1]).map_err(|_|"無法確認下載結尾。")?!=0 {
                return Err("下載內容超過預期大小。".into());
            }
            Ok(())
        })();
        file.sync_all().map_err(local::ioerr)?;
        outcome?;
    }
    if let Err(err)=verify(&mut file,item,cancel) {
        if !cancel.load(std::sync::atomic::Ordering::Acquire) && err.contains("SHA-256") {
            check_owner(&mut dirs,&owner,&file)?;
            local::delete(file)?;
            if let Some(marker)=dirs.file(&owner,true)? {local::delete(marker)?;}
        }
        return Err(err);
    }
    stopped(cancel)?;
    let expected=local::identity(&file)?;
    local::publish(&file,target,false)?;
    drop(file);
    if let Some(marker)=dirs.file(&owner,true)? {local::delete(marker)?;}
    let file=dirs.file(target,false)?.ok_or("無法取得已下載的模型檔案。")?;
    if local::identity(&file)?!=expected {return Err("模型檔案在發布後已變更。".into());}
    progress(item.size);
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resume_requires_exact_range_and_identity_encoding() {
        let mut h=HeaderMap::new();
        h.insert(CONTENT_RANGE,"bytes 20-99/100".parse().unwrap());
        h.insert(CONTENT_LENGTH,"80".parse().unwrap());
        assert!(check_response(StatusCode::PARTIAL_CONTENT,&h,20,100).is_ok());
        assert!(check_response(StatusCode::PARTIAL_CONTENT,&h,21,100).is_err());
        assert!(check_response(StatusCode::OK,&h,20,100).is_err());
        h.insert(CONTENT_ENCODING,"gzip".parse().unwrap());
        assert!(check_response(StatusCode::PARTIAL_CONTENT,&h,20,100).is_err());
    }

    #[test]
    fn cdn_policy_is_exact_and_separate() {
        let parse=|s|Url::parse(s).unwrap();
        assert!(host(&parse("https://cas-bridge.xethub.hf.co/x"),false));
        assert!(host(&parse("https://release-assets.githubusercontent.com/x"),true));
        assert!(!host(&parse("https://release-assets.githubusercontent.com/x"),false));
        for bad in ["https://huggingface.co.evil.org/x","http://huggingface.co/x",
            "https://u@huggingface.co/x","https://huggingface.co:90/x"] {
            assert!(!host(&parse(bad),false));
        }
    }
}

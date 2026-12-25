use super::{Offer, Part};
use regex::Regex;
use reqwest::{
    blocking::{Client, Response},
    header::{HeaderMap, ACCEPT_ENCODING, CONTENT_ENCODING, CONTENT_LENGTH, CONTENT_RANGE, RANGE},
    redirect::Policy, StatusCode, Url,
};
use serde_json::Value;
use std::{collections::BTreeMap, io::Read, sync::OnceLock, time::{Duration, Instant}};

const API: &str = "https://huggingface.co/api/models";
const GATED: &str = "此模型需登入或先同意條款，目前不支援下載。";
const META_MAX: u64 = 8 * 1024 * 1024;

fn approved(url: &Url, downloads: bool) -> bool {
    if url.scheme() != "https" || url.port_or_known_default() != Some(443)
        || !url.username().is_empty() || url.password().is_some() || url.fragment().is_some() {
        return false;
    }
    match url.host_str() {
        Some("huggingface.co") => true,
        Some("cas-bridge.xethub.hf.co" | "cas-bridge.xethub-eu.hf.co" | "cdn-lfs.huggingface.co"
            | "cdn-lfs.hf.co" | "cdn-lfs-us-1.hf.co" | "cdn-lfs-eu-1.hf.co"
            | "us.aws.cdn.hf.co" | "us.gcp.cdn.hf.co" | "eu.aws.cdn.hf.co") => downloads,
        _ => false,
    }
}

fn client(downloads: bool, seconds: u64) -> Result<Client,String> {
    Client::builder().no_proxy().referer(false).no_gzip().no_brotli().no_zstd().no_deflate()
        .connect_timeout(Duration::from_secs(4))
        .timeout(Duration::from_secs(seconds)).user_agent("NexaForgeAI-ModelStore")
        .redirect(Policy::custom(move |attempt| {
            if attempt.previous().len() < 6 && approved(attempt.url(), downloads) {
                attempt.follow()
            } else { attempt.error("未允許的轉址") }
        })).build().map_err(|_| "無法建立 Hugging Face 連線。".into())
}

fn http_error(status: StatusCode) -> String {
    match status.as_u16() {
        401 | 403 => GATED.into(),
        429 => "Hugging Face 暫時限制查詢次數，請稍後再試。".into(),
        _ => format!("Hugging Face 回應 HTTP {}。",status.as_u16()),
    }
}

fn metadata(request: reqwest::blocking::RequestBuilder) -> Result<Value,String> {
    let response = request.send().map_err(|_| "無法連線至 Hugging Face，或查詢已逾時。")?;
    if !response.status().is_success() { return Err(http_error(response.status())); }
    let mut buf = Vec::new();
    response.take(META_MAX+1).read_to_end(&mut buf).map_err(|_| "無法讀取模型資訊。")?;
    if buf.len() as u64 > META_MAX { return Err("模型資訊超過大小限制。".into()); }
    serde_json::from_slice(&buf).map_err(|_| "模型資訊格式錯誤。".into())
}

pub fn online() -> Result<(),String> {
    let response = client(false,5)?.get(format!("{API}?limit=1")).send()
        .map_err(|_| "無法連線至 Hugging Face，請確認網路後再試。")?;
    if response.status().is_success() { Ok(()) } else { Err(http_error(response.status())) }
}

fn hex(value:&str, n:usize) -> bool {
    value.len() == n && value.bytes().all(|b| b.is_ascii_hexdigit())
}

fn repo_id(id:&str) -> bool {
    id.split_once('/').is_some_and(|(owner,name)| [owner,name].iter().all(|s|
        !s.is_empty() && s.len() <= 96 && !s.starts_with(['.','-']) && !s.ends_with(['.','-'])
        && !s.contains("..") && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))))
}

fn model_file(name:&str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".gguf") && !["mmproj","mtp-","mtp_","imatrix","tokenizer","embedding","reranker","adapter-model"]
        .iter().any(|s| lower.contains(s)) && name.len() <= 512 && name.split('/').all(|s| {
        let stem = s.split('.').next().unwrap_or("").trim_end().to_ascii_uppercase();
        !s.is_empty() && !s.starts_with('.') && !s.ends_with(['.',' ']) && s.len() <= 255
        && s.chars().all(|c| !c.is_control() && !r#"\/:*?"<>|%#"#.contains(c))
        && !matches!(stem.as_str(),"CON"|"NUL"|"AUX"|"PRN"|"CONIN$"|"CONOUT$")
        && !["COM","LPT"].iter().any(|p| stem.strip_prefix(p).is_some_and(|v|
            matches!(v,"0"|"1"|"2"|"3"|"4"|"5"|"6"|"7"|"8"|"9"|"¹"|"²"|"³")))
    })
}

fn tags(v:&Value) -> impl Iterator<Item=&str> {
    v["tags"].as_array().into_iter().flatten().filter_map(Value::as_str)
}

fn hidden(v:&Value) -> bool {
    v["private"] == true || v["disabled"] == true || v["cardData"]["not-for-all-audiences"] == true
        || tags(v).any(|s| matches!(s.to_ascii_lowercase().as_str(),
            "not-for-all-audiences"|"nsfw"|"adult"|"18+"|"explicit"))
}

fn chat(v:&Value, repo:&str) -> bool {
    let id = repo.to_ascii_lowercase();
    // Include text-capable multimodal weights only for our verified chat
    // snapshots. No projector or media generation artifacts are offered.
    if super::recommendations().is_ok_and(|rows|rows.iter().any(|k|k.repo==repo && k.revision==v["sha"])) {return true}
    // Some chat models also accept a separate vision projector. Only the
    // standalone language GGUF is eligible here, never the projector.
    let chat_weights=matches!(v["gguf"]["architecture"].as_str(),
        Some("qwen35"|"qwen35moe"|"gemma4"|"qwen4exp"));
    if ["-vl-","-vision-","-audio-","embedding","rerank","whisper","stable-diffusion","text-to-speech"].iter().any(|t| id.contains(t))
        || v["pipeline_tag"].as_str().is_some_and(|p| !matches!(p,"text-generation"|"conversational") && !(chat_weights && p=="image-text-to-text"))
        || tags(v).any(|s| matches!(s,"feature-extraction"|"sentence-similarity"|"text-ranking"|"text-to-image"|"text-to-speech")) {
        return false;
    }
    tags(v).any(|s| matches!(s,"conversational"|"chat"|"instruct"))
        || v["gguf"]["chat_template"].as_str().is_some_and(|s| !s.is_empty())
        || id.contains("instruct") || id.contains("chat")
}

fn publisher(v:&Value, repo:&str) -> &'static str {
    let owner = repo.split('/').next();
    let quantized = tags(v).filter_map(|s| s.strip_prefix("base_model:quantized:"))
        .filter(|s| repo_id(s)).collect::<Vec<_>>();
    if quantized.iter().any(|s| s.split('/').next() != owner) { return "conversion"; }
    if !quantized.is_empty() { return "official"; }
    let base = &v["cardData"]["base_model"];
    let sources = base.as_str().into_iter().chain(base.as_array().into_iter().flatten().filter_map(Value::as_str))
        .filter(|s| repo_id(s));
    let mut same = false;
    for source in sources {
        // A different base alone may describe a fine-tune rather than a conversion.
        if source.split('/').next() != owner { return "unknown"; }
        same = true;
    }
    if same { "official" } else { "unknown" }
}

fn commercial(license:&str) -> &'static str {
    match license {
        "apache-2.0"|"mit"|"bsd-2-clause"|"bsd-3-clause"|"cc0-1.0" => "yes",
        "cc-by-nc-4.0"|"cc-by-nc-sa-4.0"|"cc-by-nc-nd-4.0" => "no",
        "cc-by-4.0"|"cc-by-sa-4.0"|"llama3"|"llama3.1"|"llama3.2"|"gemma" => "conditional",
        _ => "unknown",
    }
}

fn shard(name:&str) -> Option<(&str,u32,u32)> {
    static RE:OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"(?i)^(.+)-(\d{5})-of-(\d{5})\.gguf$").unwrap());
    let Some(m) = re.captures(name) else {
        return (!name.to_ascii_lowercase().contains("-of-")).then_some((name,1,1));
    };
    let i = m[2].parse().ok()?;
    let n = m[3].parse().ok()?;
    (i > 0 && i <= n).then_some((m.get(1)?.as_str(),i,n))
}

fn quant(group:&str) -> String {
    static RE:OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"(?i)(?:^|[./_-])((?:[it]?q[0-9][a-z0-9_]*|bf16|f16|f32))(?:[./-]|$)").unwrap());
    re.captures_iter(group).last().map(|c|c[1].to_ascii_uppercase()).unwrap_or_else(|| "unknown".into())
}

fn offers(v:&Value,repo:&str) -> Vec<Offer> {
    if v["id"] != repo || hidden(v) || !chat(v,repo) { return Vec::new(); }
    let revision = v["sha"].as_str().unwrap_or("");
    let license = match &v["cardData"]["license"] {
        Value::String(s)=>s.as_str(),
        Value::Null=>{
            let mut licenses=tags(v).filter_map(|t|t.strip_prefix("license:"));
            let first=licenses.next().unwrap_or("");
            if licenses.next().is_none(){first}else{""}
        }
        _=>"",
    };
    let gated = !matches!(&v["gated"],Value::Bool(false)|Value::Null);
    let arch = v["gguf"]["architecture"].as_str().unwrap_or("unknown");
    let unsupported = matches!(arch,"clip"|"bert"|"nomic-bert"|"t5encoder");
    let mut base = Offer {
        repo:repo.into(),revision:revision.into(),title:repo.split('/').nth(1).unwrap_or(repo).into(),
        quant:"unknown".into(),parts:Vec::new(),license:license.into(),commercial:commercial(license).into(),
        publisher_kind:publisher(v,repo).into(),updated:v["lastModified"].as_str().map(String::from),
        downloads:v["downloads"].as_u64(),architecture:arch.into(),support:if unsupported {"unsupported"} else {"unknown"}.into(),
        blocked:if gated { Some(GATED.into()) } else if unsupported {Some("目前的對話引擎不支援此架構。".into())}
            else if !hex(revision,40) {Some("無法確認模型版本。".into())} else {None},
        description:format!("Hugging Face 發布者：{}",repo.split('/').next().unwrap_or(repo)),
        layers:None,moe:false,lazy_bytes:0,
    };
    let mut groups:BTreeMap<&str,Vec<(u32,u32,Part)>> = BTreeMap::new();
    for file in v["siblings"].as_array().into_iter().flatten() {
        let Some(name) = file["rfilename"].as_str().filter(|s| model_file(s)) else {continue};
        let Some((group,i,n)) = shard(name) else {continue};
        let bytes = file["size"].as_u64().or_else(|| file["lfs"]["size"].as_u64()).unwrap_or(0);
        let sha = file["lfs"]["sha256"].as_str().unwrap_or("");
        groups.entry(group).or_default().push((i,n,Part{name:name.into(),bytes,sha256:sha.into()}));
    }
    if groups.is_empty() && gated { return vec![base]; }
    groups.into_iter().map(|(group,mut entries)| {
        entries.sort_by_key(|item| item.0);
        base.quant = quant(group);
        let mut offer = base.clone();
        if !entries.iter().enumerate().all(|(index,(i,n,p))| *i as usize == index+1 && *n as usize == entries.len()
            && p.bytes > 0 && hex(&p.sha256,64)) {
            offer.blocked.get_or_insert_with(|| "模型缺少完整分片、大小或 SHA-256。".into());
        }
        offer.parts = entries.into_iter().map(|(_,_,part)|part).collect();
        offer
    }).collect()
}

pub fn search(query:&str) -> Result<Vec<Offer>,String> {
    let query = query.trim();
    if query.len() > 256 { return Err("搜尋字串過長。".into()); }
    let c = client(false,12)?;
    if repo_id(query) {
        match metadata(c.get(format!("{API}/{query}?blobs=true"))) {
            Ok(v) => {
                let id = v["id"].as_str().filter(|id| repo_id(id) && id.eq_ignore_ascii_case(query)).ok_or("模型代號不符。")?;
                return Ok(offers(&v,id));
            }
            // Some gated repositories expose only their public search card.
            Err(e) if e == GATED => (),
            Err(e) => return Err(e),
        }
    }
    let hits = metadata(c.get(Url::parse_with_params(API,[("filter","gguf"),("search",query),("sort","downloads"),("direction","-1"),("limit","12")]).map_err(|_|"搜尋條件無效。")?))?;
    let deadline = Instant::now() + Duration::from_secs(25);
    let mut output = Vec::new();
    let mut failure = None;
    for item in hits.as_array().ok_or("搜尋結果格式錯誤。")?.iter().take(12).filter(|v| !hidden(v)) {
        let Some(id) = item["id"].as_str().filter(|s| repo_id(s)) else {continue};
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {failure = Some("搜尋模型資訊逾時。".into()); break;}
        match metadata(c.get(format!("{API}/{id}?blobs=true")).timeout(remaining.min(Duration::from_secs(8)))) {
            Ok(v) => output.extend(offers(&v,id)),
            Err(e) if e == GATED => {
                let mut card = item.clone();
                card["gated"] = Value::Bool(true);
                output.extend(offers(&card,id));
                failure = Some(e);
            }
            Err(e) => failure = Some(e),
        }
    }
    if output.is_empty() { if let Some(e) = failure { return Err(e); } }
    Ok(output)
}

fn download_url(o:&Offer,p:&Part,offset:u64) -> Result<Url,String> {
    if o.blocked.is_some() || o.support == "unsupported" || !repo_id(&o.repo) || !hex(&o.revision,40)
        || !o.parts.contains(p) || !model_file(&p.name) || !hex(&p.sha256,64) || offset >= p.bytes {
        return Err("模型來源、固定版本、檔案或續傳位置無效。".into());
    }
    let mut url = Url::parse("https://huggingface.co").expect("static HTTPS URL");
    url.path_segments_mut().expect("static base").extend(o.repo.split('/')).push("resolve")
        .push(&o.revision).extend(p.name.split('/'));
    Ok(url)
}

fn check_response(status:StatusCode,h:&HeaderMap,offset:u64,size:u64) -> Result<(),String> {
    if !status.is_success() {return Err(http_error(status));}
    if offset >= size || h.get(CONTENT_ENCODING).is_some_and(|v| v.as_bytes() != b"identity") {
        return Err("無法確認檔案內容編碼或下載長度。".into());
    }
    let length = h.get(CONTENT_LENGTH).map(|v| v.to_str().ok().and_then(|s|s.parse::<u64>().ok()));
    if length.is_some_and(|n| n != Some(size-offset)) {return Err("檔案長度與固定版本不符。".into());}
    if status == StatusCode::PARTIAL_CONTENT {
        let expected = format!("bytes {offset}-{}/{size}",size-1);
        if h.get(CONTENT_RANGE).and_then(|v| v.to_str().ok()) == Some(&expected) {return Ok(());}
    } else if offset == 0 && status == StatusCode::OK && !h.contains_key(CONTENT_RANGE) {return Ok(());}
    Err("伺服器回應的檔案範圍不符，已停止下載。".into())
}

pub fn stream(o:&Offer,p:&Part,offset:u64) -> Result<Response,String> {
    let url = download_url(o,p,offset)?;
    let mut req = client(true,25)?.get(url).header(ACCEPT_ENCODING,"identity");
    if offset > 0 {req = req.header(RANGE,format!("bytes={offset}-"));}
    let response = req.send().map_err(|_| "模型下載連線失敗、轉址不允許或已逾時。")?;
    if response.headers().get("x-repo-commit").is_some_and(|v| !v.as_bytes().eq_ignore_ascii_case(o.revision.as_bytes())) {
        return Err("伺服器回應的模型版本不符。".into());
    }
    check_response(response.status(),response.headers(),offset,p.bytes)?;
    Ok(response)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn model() -> Value {
        let sibling = |name:&str| json!({"rfilename":name,"size":100,"lfs":{"size":100,"sha256":"a".repeat(64)}});
        json!({"id":"Org/Chat","sha":"b".repeat(40),"tags":["gguf","conversational"],"gated":false,
            "cardData":{"license":"apache-2.0","base_model":"Org/Base"},"siblings":[
                sibling("Q4_K_M/Chat-Q4_K_M-00002-of-00002.gguf"),
                sibling("Q4_K_M/Chat-Q4_K_M-00001-of-00002.gguf"), sibling("mmproj-f16.gguf")]})
    }

    #[test]
    fn groups_and_sorts_complete_shards_and_blocks_incomplete_sets() {
        let mut v = model();
        let list = offers(&v,"Org/Chat");
        assert_eq!(list.len(),1);
        let o = &list[0];
        assert_eq!(o.quant,"Q4_K_M");
        assert_eq!(o.parts.len(),2);
        assert!(o.parts[0].name.contains("00001-of-00002"));
        assert!(o.blocked.is_none());
        assert_eq!(o.publisher_kind,"official");
        assert_eq!(o.commercial,"yes");
        assert_eq!(o.support,"unknown");
        v["siblings"].as_array_mut().unwrap().remove(1);
        assert!(offers(&v,"Org/Chat")[0].blocked.is_some());
    }

    #[test]
    fn hides_adult_and_nonchat_and_marks_gated() {
        let mut v = model();
        v["gated"] = json!("manual");
        assert_eq!(offers(&v,"Org/Chat")[0].blocked.as_deref(),Some(GATED));
        v["cardData"]["license"]=json!(["apache-2.0","some-other-license"]);
        assert_eq!(offers(&v,"Org/Chat")[0].commercial,"unknown");
        v["tags"] = json!(["not-for-all-audiences"]);
        assert!(offers(&v,"Org/Chat").is_empty());
        v["tags"] = json!(["gguf"]);
        v["pipeline_tag"]=json!("image-text-to-text");
        v["gguf"]=json!({"architecture":"qwen35"});
        assert_eq!(offers(&v,"Org/Chat").len(),1);
        v["pipeline_tag"] = json!("text-to-image");
        assert!(offers(&v,"Org/Chat").is_empty());
        v["pipeline_tag"] = json!("feature-extraction");
        assert!(offers(&v,"Org/Chat").is_empty());
    }

    #[test]
    fn download_targets_require_pinned_revision_approved_host_and_safe_paths() {
        let mut o = offers(&model(),"Org/Chat").remove(0);
        let mut part = o.parts[0].clone();
        assert!(download_url(&o,&part,17).unwrap().as_str().contains(&format!("/resolve/{}/",o.revision)));
        o.revision = "main".into();
        assert!(download_url(&o,&part,0).is_err());
        o.revision = "a".repeat(40);
        part.name = "../new.gguf".into();
        o.parts = vec![part.clone()];
        assert!(download_url(&o,&part,0).is_err());
        for url in ["https://huggingface.co.example.org/x","https://huggingface.co:81/x",
            "http://huggingface.co/x","https://u@huggingface.co/x","https://example.hf.co/x"] {
            assert!(!approved(&Url::parse(url).unwrap(),true));
        }
        let bridge = Url::parse("https://cas-bridge.xethub.hf.co/x").unwrap();
        assert!(approved(&bridge,true));
        assert!(!approved(&bridge,false));
    }

    #[test]
    fn resume_requires_exact_status_start_end_total_and_length() {
        let mut h = HeaderMap::new();
        h.insert(CONTENT_LENGTH,"80".parse().unwrap());
        assert!(check_response(StatusCode::OK,&h,20,100).is_err());
        for range in ["bytes 0-99/100","bytes 20-99/*","bytes 20-100/101","bytes 20-98/100"] {
            h.insert(CONTENT_RANGE,range.parse().unwrap());
            assert!(check_response(StatusCode::PARTIAL_CONTENT,&h,20,100).is_err());
        }
        h.insert(CONTENT_RANGE,"bytes 20-99/100".parse().unwrap());
        assert!(check_response(StatusCode::PARTIAL_CONTENT,&h,20,100).is_ok());
        h.insert(CONTENT_LENGTH,"81".parse().unwrap());
        assert!(check_response(StatusCode::PARTIAL_CONTENT,&h,20,100).is_err());
    }
}

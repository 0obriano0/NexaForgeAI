#[path = "runtime/job.rs"]
pub(crate) mod job;
#[path = "runtime/stream.rs"]
mod stream;
use std::sync::atomic::{AtomicBool, Ordering};
#[path = "runtime/log.rs"]
mod log;

use job::Job;
use log::{Evidence, Log};
use reqwest::blocking::{Client, Response};
use serde::Serialize;
use serde_json::{json, Value};
use std::{env, io::Read, net::TcpListener, os::windows::process::CommandExt, path::PathBuf,
    process::{Child,Command,Stdio}, sync::{Arc,Mutex}, thread, time::{Duration,Instant}};

#[derive(Clone, Serialize)]
#[serde(rename_all="camelCase")]
pub struct Status {
    pub state: String, pub name: Option<String>, pub pid: Option<u32>, pub port: Option<u16>,
    pub error: Option<String>, pub gpu: Option<String>,
    pub context:u32, pub gpu_layers:Option<u32>, pub cpu_moe:Option<u32>, pub model_path:Option<PathBuf>,
}
#[derive(Serialize)]
#[serde(rename_all="camelCase")]
pub struct Reply { pub text: String, pub tokens_per_second: f64, pub finish:String }

struct Running {
    context:u32, gpu_layers:Option<u32>, cpu_moe:Option<u32>, model:PathBuf,
    job: Job, child: Child, port: u16, key: String, evidence: Arc<Mutex<Evidence>>,
    unhealthy_since: Option<Instant>, launched: Instant, ready_once: bool, asking: bool,
}
#[derive(Default)]
struct Inner { process: Option<Running>, generation: u64, name: Option<String>, error: Option<String> }
pub struct Runtime { inner: Mutex<Inner>, log: Arc<Log> }

fn client() -> Result<Client,String> {
    Client::builder().no_proxy().redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(1)).build().map_err(|_| "無法建立本機 HTTP 用戶端。".into())
}

fn read_json(response: Response) -> Result<Value,String> {
    let code = response.status();
    let mut bytes = Vec::new();
    response.take(1024*1024+1).read_to_end(&mut bytes).map_err(|_| "無法讀取引擎回應。")?;
    if bytes.len() > 1024*1024 { return Err("引擎回應超過大小限制。".into()); }
    if !code.is_success() { return Err(http_error(code.as_u16(), &bytes)); }
    serde_json::from_slice(&bytes).map_err(|_| "引擎回應的 JSON 格式不正確。".into())
}

fn http_error(code:u16, bytes:&[u8]) -> String {
        let detail = match code {
            400 | 413 | 422 if String::from_utf8_lossy(bytes).to_ascii_lowercase().contains("context") =>
                "訊息超出模型的上下文限制",
            400 | 422 => "引擎拒絕訊息格式或參數",
            401 | 403 => "工作階段驗證失敗",
            404 => "引擎無此模型或端點",
            429 | 503 => "引擎忙碌或模型尚未就緒",
            500..=599 => "引擎內部執行失敗，請查看引擎日誌",
            _ => "本機服務未接受要求",
        };
    format!("HTTP {code}：{detail}。")
}

fn session_key() -> Result<String,String> {
    #[link(name="bcrypt")]
    unsafe extern "system" { fn BCryptGenRandom(provider: *mut std::ffi::c_void, buf:*mut u8, len:u32, flags:u32) -> i32; }
    let mut bytes = [0;32];
    if unsafe { BCryptGenRandom(std::ptr::null_mut(),bytes.as_mut_ptr(),32,2) } != 0 {
        return Err("無法建立本機服務的工作階段金鑰。".into());
    }
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

fn launch(exe: PathBuf, model: PathBuf, context:u32, gpu_layers:Option<u32>, cpu_moe:Option<u32>, projector:Option<&std::path::Path>, log: &Arc<Log>) -> Result<Running,String> {
    if !exe.is_absolute() || !exe.is_file() || !model.is_absolute() || !model.is_file() {
        return Err("引擎與模型都需要現有檔案的完整路徑。".into());
    }
    let listener = (if projector.is_some() {TcpListener::bind(("127.0.0.1",0))}
        else {TcpListener::bind(("127.0.0.1",8080)).or_else(|_| TcpListener::bind(("127.0.0.1",0)))})
        .map_err(|e| format!("無法配置本機連接埠：{e}"))?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let key = session_key()?;
    let job = Job::new().map_err(|e| format!("無法建立 Windows 程序群組：{e}"))?;
    let mut command = Command::new(&exe);
    command.current_dir(exe.parent().ok_or("引擎路徑無效。")?).env_clear();
    for var in ["SystemRoot","WINDIR","TEMP","TMP","LOCALAPPDATA"] {
        if let Some(value) = env::var_os(var) { command.env(var,value); }
    }
    if let Some(root) = env::var_os("SystemRoot") {
        command.env("PATH",PathBuf::from(root).join("System32"));
    }
    command.env("LLAMA_API_KEY",&key);
    if let Some(n) = cpu_moe {
        log.push(&format!("要求 MoE 專家分載：--n-gpu-layers all --n-cpu-moe {n}。"));
        command.args(["--n-cpu-moe",&n.to_string()]);
    }
    if let Some(path)=projector {
        command.arg("--mmproj").arg(path).args(["--image-max-tokens","280","--batch-size","2048"]);
    } else {
        command.arg("--no-mmproj");
    }
    command.args(["--host","127.0.0.1","--port",&port.to_string(),"--no-ui","--device","CUDA0",
        "--log-verbosity",if cpu_moe.is_some() { "5" } else { "4" },"--log-colors","off",
        "--offline","--lazy-mode","auto","--fit","off","--n-gpu-layers",&gpu_layers.map_or_else(|| "all".into(), |n| n.to_string()),"--ctx-size",&context.to_string(),"--no-context-shift","--reasoning","auto","--reasoning-format","deepseek","--parallel","1",
        "--alias","nexaforge-local","-m"]).arg(&model)
        .creation_flags(0x08000000).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    drop(listener);
    let mut child = command.spawn().map_err(|e| format!("無法啟動 llama-server：{e}"))?;
    if let Err(e) = job.assign(&child) {
        let _ = child.kill(); let _ = child.wait();
        return Err(format!("Windows 無法接管引擎程序：{e}"));
    }
    let evidence = Arc::new(Mutex::new(Evidence::default()));
    log::drain(child.stdout.take().unwrap(),evidence.clone(),log.clone());
    log::drain(child.stderr.take().unwrap(),evidence.clone(),log.clone());
    log.push(&format!("啟動 llama-server，PID {}，本機連接埠 {port}。",child.id()));
    Ok(Running { model,context,gpu_layers,cpu_moe,job,child,port,key,evidence,unhealthy_since:None,launched:Instant::now(),ready_once:false,asking:false })
}

impl Runtime {
    pub fn new(log_dir: PathBuf) -> Self {
        Self { inner:Mutex::default(),log:Arc::new(Log::new(log_dir)) }
    }
    pub fn record(&self,message:&str) { self.log.push(message); }
    pub fn logs(&self) -> Vec<String> { self.log.entries() }

    pub fn start_config(&self,exe:PathBuf, model:PathBuf, name:String, ctx:u32, gpu_layers:Option<u32>, cpu_moe:Option<u32>) -> Result<(),String> {
        self.start_inner(exe,model,name,ctx,gpu_layers,cpu_moe,None)
    }

    pub(crate) fn start_vision(&self,exe:PathBuf, model:PathBuf, name:String, ctx:u32, projector:&std::path::Path) -> Result<(),String> {
        self.start_inner(exe,model,name,ctx,None,None,Some(projector))
    }

    fn start_inner(&self,exe:PathBuf, model:PathBuf, name:String, ctx:u32, gpu_layers:Option<u32>, cpu_moe:Option<u32>, projector:Option<&std::path::Path>) -> Result<(),String> {
        if let Some(n) = cpu_moe {
            if gpu_layers.is_some() || n == 0 || n > i32::MAX as u32 {
                return Err("MoE 專家分載需指定正整數層數，且不可同時設定 GPU 層數。".into());
            }
        }
        if ctx == 0 || ctx > i32::MAX as u32 || gpu_layers.is_some_and(|n| n == 0 || n > i32::MAX as u32) {
            return Err("上下文長度與 GPU 層數必須為有效正整數。".into());
        }
        let generation = {
            let mut state = self.inner.lock().unwrap();
            self.inspect(&mut state);
            if state.process.is_some() { return Err("已有引擎執行中，請先停止。".into()); }
            state.generation += 1;
            state.name = Some(name);
            state.error = None;
            match launch(exe,model,ctx,gpu_layers,cpu_moe,projector,&self.log) {
                Ok(p) => state.process = Some(p),
                Err(e) => { self.fail(&mut state,&e); return Err(e); }
            }
            state.generation
        };
        loop {
            {
                let mut state = self.inner.lock().unwrap();
                if state.generation != generation { return Err("啟動已取消。".into()); }
                let status = self.inspect(&mut state);
                if status.state == "ready" { return Ok(()); }
                if let Some(e) = status.error { return Err(e); }
            }
            thread::sleep(Duration::from_millis(250));
        }
    }

    fn reap(state:&mut Inner) -> Result<(),String> {
        if let Some(mut p) = state.process.take() {
            drop(p.job);
            p.child.wait().map_err(|e| format!("等候引擎結束失敗：{e}"))?;
        }
        Ok(())
    }
    fn fail(&self,state:&mut Inner,message:&str) {
        let cleanup = Self::reap(state).err();
        let message = cleanup.map_or_else(|| message.to_owned(),|e| format!("{message} {e}"));
        self.record(&message);
        state.error = Some(log::sanitize(&message));
    }
    pub fn stop(&self) -> Result<(),String> {
        let mut state = self.inner.lock().unwrap();
        state.generation += 1;
        Self::reap(&mut state)?;
        state.error = None; state.name = None;
        self.record("引擎已停止。");
        Ok(())
    }

    fn inspect(&self,state:&mut Inner) -> Status {
        let mut ready = false;
        if let Some(p) = state.process.as_mut() {
            let failure = match p.child.try_wait() {
                Ok(Some(exit)) => {
                    let reason = p.evidence.lock().unwrap().error.clone().unwrap_or_default();
                    Some(format!("引擎已結束（{exit}）。{reason}"))
                }
                Err(e) => Some(format!("無法查詢引擎程序：{e}")),
                Ok(None) => {
                    let url = format!("http://127.0.0.1:{}/health",p.port);
                    let healthy = client().and_then(|c| c.get(url).bearer_auth(&p.key)
                        .timeout(Duration::from_millis(700)).send().map_err(|_| String::new()))
                        .and_then(read_json).is_ok_and(|v| v["status"]=="ok");
                    let gpu = p.evidence.lock().unwrap();
                    ready = healthy && gpu.matches_placement(p.gpu_layers,p.cpu_moe);
                    if ready {
                        if !p.ready_once {
                            self.record(&format!("健康檢查通過，已確認 CUDA0 模型緩衝區與 {} 層卸載。", gpu.layers));
                            if let Some(n) = p.cpu_moe {
                                self.record(&format!("已確認前 {n} 層的 MoE 專家權重分載到 CPU。"));
                            }
                        }
                        p.ready_once = true; p.unhealthy_since = None; None
                    } else if healthy && p.unhealthy_since.get_or_insert_with(Instant::now).elapsed() > Duration::from_secs(4) {
                        Some(if p.cpu_moe.is_some() {
                            "無法確認 CUDA0 模型層與指定層數的 CPU 專家權重配置，已停止。"
                        } else { "引擎未能證實指定模式的 CUDA0 模型層卸載，已停止。" }.into())
                    } else if p.ready_once && p.unhealthy_since.get_or_insert_with(Instant::now).elapsed() > Duration::from_secs(15) {
                        Some("本機引擎健康檢查持續失敗，已停止。".into())
                    } else if !p.ready_once && p.launched.elapsed() > Duration::from_secs(120) {
                        Some(format!("模型載入逾時。{}",gpu.error.as_deref().unwrap_or("")))
                    } else { None }
                }
            };
            if let Some(e) = failure { self.fail(state,&e); }
        }
        let p = state.process.as_ref();
        Status {
            state: (if state.error.is_some() {"error"} else if ready {"ready"} else if p.is_some() {"starting"} else {"stopped"}).into(),
            name:state.name.clone(),pid:p.map(|p| p.child.id()),port:p.map(|p| p.port),error:state.error.clone(),
            context:p.map_or(0, |p| p.context),gpu_layers:p.and_then(|p| p.gpu_layers),cpu_moe:p.and_then(|p| p.cpu_moe),model_path:p.map(|p|p.model.clone()),
            gpu:ready.then(|| "CUDA0".into()),
        }
    }
    pub fn status(&self) -> Status { self.inspect(&mut self.inner.lock().unwrap()) }

    pub fn test(&self,prompt:String,system:String,limit:u32) -> Result<Reply,String> {
        if prompt.trim().is_empty() { return Err("請輸入測試訊息。".into()); }
        let mut messages = Vec::new();
        if !system.is_empty() { messages.push(json!({"role":"system","content":system})); }
        messages.push(json!({"role":"user","content":prompt}));
        self.request(|port,key| infer(port,key,messages,limit,&self.log))
    }

    pub(crate) fn ask_vision(&self,messages:Vec<Value>)->Result<String,String>{
        self.request(|port,key|{
            let response=client()?.post(format!("http://127.0.0.1:{port}/v1/chat/completions"))
                .bearer_auth(key).timeout(Duration::from_secs(180))
                .json(&payload(messages,1024,false,false)?).send()
                .map_err(|e|if e.is_timeout() {"看圖推理逾時。"} else {"本機看圖推理連線中斷。"})?;
            let body=read_json(response)?;
            body["choices"][0]["message"]["content"].as_str().map(str::trim)
                .filter(|s|!s.is_empty()).map(str::to_owned).ok_or_else(||"看圖模型沒有傳回正式回答。".into())
        })
    }

    pub fn stream(&self,messages:Vec<Value>,limit:u32,thinking:bool,cancel:&AtomicBool,emit:impl FnMut(&str,bool)->Result<(),String>) -> Result<String,String> {
        if cancel.load(Ordering::Acquire) { return Ok("cancelled".into()); }
        self.request(|port,key| stream::run(port,key,messages,limit,thinking,cancel,emit,|line| self.record(line)))
    }

    fn request<T>(&self, run:impl FnOnce(u16,&str)->Result<T,String>) -> Result<T,String> {
        let (port,key,generation) = {
            let mut state = self.inner.lock().unwrap();
            if self.inspect(&mut state).state != "ready" { return Err("引擎尚未就緒。".into()); }
            let p = state.process.as_mut().unwrap();
            if p.asking { return Err("已有推理要求執行中。".into()); }
            p.asking = true;
            p.evidence.lock().unwrap().private = true;
            (p.port,p.key.clone(),state.generation)
        };
        let result = run(port,&key);
        let mut state = self.inner.lock().unwrap();
        if generation != state.generation { return Err("推理已取消。".into()); }
        if let Some(p) = state.process.as_mut() { p.asking = false; }
        if result.is_err() { self.record("本機推理要求失敗。"); }
        result
    }
}

fn payload(messages:Vec<Value>,limit:u32,stream:bool,thinking:bool) -> Result<Value,String> {
    if messages.is_empty() || limit == 0 || limit > i32::MAX as u32 { return Err("請提供對話訊息及有效回覆上限。".into()); }
    let mut body = json!({"model":"nexaforge-local","messages":messages,"stream":stream,"max_tokens":limit,
        "temperature":0.3,"chat_template_kwargs":{"enable_thinking":thinking}});
    if stream {body["stream_options"] = json!({"include_usage":true});}
    Ok(body)
}

fn finish_reason(reason:&str, count:Option<u64>, limit:u32) -> Result<String,String> {
    match reason {
        "stop" => Ok("stop".into()),
        "length" if count.is_some_and(|n| n < u64::from(limit)) => Err("對話已達上下文長度限制。請調高上下文或開啟新對話。".into()),
        "length" if count.is_some() => Ok("length".into()),
        "length" => Err("引擎已達長度限制，缺少用量資料以判定原因。".into()),
        _ => Err("引擎傳回未知的結束原因。".into()),
    }
}

fn timing_line(timings:&Value) -> Option<String> {
    let rate = timings["predicted_per_second"].as_f64().filter(|n| n.is_finite() && *n >= 0.0)?;
    let count = timings["predicted_n"].as_u64()?;
    Some(format!("predicted_per_second={rate:.3} predicted_n={count}"))
}

fn infer(port:u16,key:&str,messages:Vec<Value>,limit:u32,log:&Log) -> Result<Reply,String> {
    let response = client()?.post(format!("http://127.0.0.1:{port}/v1/chat/completions"))
        .bearer_auth(key).timeout(Duration::from_secs(1800)).json(&payload(messages,limit,false,false)?).send().map_err(|e| if e.is_timeout() {"推理逾時。"} else {"本機推理連線中斷。"})?;
    let body = read_json(response)?;
    if let Some(line) = timing_line(&body["timings"]) { log.push(&line); }
    let finish = finish_reason(body["choices"][0]["finish_reason"].as_str().unwrap_or(""),body["usage"]["completion_tokens"].as_u64(),limit)?;
    let text = body["choices"][0]["message"]["content"].as_str().map(str::trim)
        .filter(|s| !s.is_empty()).ok_or("引擎未傳回文字。")?.to_owned();
    let tokens_per_second = body["timings"]["predicted_per_second"].as_f64()
        .filter(|n| n.is_finite() && *n > 0.0).ok_or("引擎未提供實測 Tokens/s。")?;
    Ok(Reply {text,tokens_per_second,finish})
}

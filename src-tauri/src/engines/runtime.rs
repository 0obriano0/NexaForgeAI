#[path = "runtime/job.rs"]
mod job;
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
}
#[derive(Serialize)]
#[serde(rename_all="camelCase")]
pub struct Reply { pub text: String, pub tokens_per_second: f64 }

struct Running {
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
    if !code.is_success() {
        let detail = match code.as_u16() {
            400 | 422 if String::from_utf8_lossy(&bytes).to_ascii_lowercase().contains("context") =>
                "訊息超出模型的上下文限制",
            400 | 422 => "引擎拒絕訊息格式或參數",
            401 | 403 => "工作階段驗證失敗",
            404 => "引擎無此模型或端點",
            429 | 503 => "引擎忙碌或模型尚未就緒",
            500..=599 => "引擎內部執行失敗，請查看引擎日誌",
            _ => "本機服務未接受要求",
        };
        return Err(format!("HTTP {}：{detail}。",code.as_u16()));
    }
    serde_json::from_slice(&bytes).map_err(|_| "引擎回應的 JSON 格式不正確。".into())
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

fn launch(exe: PathBuf, model: PathBuf, log: &Arc<Log>) -> Result<Running,String> {
    if !exe.is_absolute() || !exe.is_file() || !model.is_absolute() || !model.is_file() {
        return Err("引擎與模型都需要現有檔案的完整路徑。".into());
    }
    let listener = TcpListener::bind(("127.0.0.1",8080)).or_else(|_| TcpListener::bind(("127.0.0.1",0)))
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
    command.args(["--host","127.0.0.1","--port",&port.to_string(),"--no-ui","--device","CUDA0",
        "--log-verbosity","4","--log-colors","off",
        "--offline","--no-mmproj","--fit","off","--n-gpu-layers","999","--ctx-size","2048","--parallel","1",
        "--alias","nexaforge-local","-m"]).arg(model)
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
    Ok(Running { job,child,port,key,evidence,unhealthy_since:None,launched:Instant::now(),ready_once:false,asking:false })
}

impl Runtime {
    pub fn new(log_dir: PathBuf) -> Self {
        Self { inner:Mutex::default(),log:Arc::new(Log::new(log_dir)) }
    }
    pub fn record(&self,message:&str) { self.log.push(message); }
    pub fn logs(&self) -> Vec<String> { self.log.entries() }

    pub fn start(&self, exe:PathBuf, model:PathBuf, name:String) -> Result<(),String> {
        let generation = {
            let mut state = self.inner.lock().unwrap();
            self.inspect(&mut state);
            if state.process.is_some() { return Err("已有引擎執行中，請先停止。".into()); }
            state.generation += 1;
            state.name = Some(name);
            state.error = None;
            match launch(exe,model,&self.log) {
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
                    ready = healthy && gpu.cuda && gpu.full;
                    if ready {
                        if !p.ready_once { self.record("健康檢查通過，已確認 CUDA0 與完整 GPU 層卸載。"); }
                        p.ready_once = true; p.unhealthy_since = None; None
                    } else if healthy && p.unhealthy_since.get_or_insert_with(Instant::now).elapsed() > Duration::from_secs(4) {
                        Some("引擎未能證實所有模型層均已卸載至 CUDA0，已停止。".into())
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
            gpu:ready.then(|| "CUDA0".into()),
        }
    }
    pub fn status(&self) -> Status { self.inspect(&mut self.inner.lock().unwrap()) }

    pub fn ask(&self,prompt:String) -> Result<Reply,String> {
        if prompt.trim().is_empty() || prompt.len()>8192 { return Err("請輸入 1 至 8192 位元組的測試訊息。".into()); }
        let (port,key,generation) = {
            let mut state = self.inner.lock().unwrap();
            if self.inspect(&mut state).state != "ready" { return Err("引擎尚未就緒。".into()); }
            let p = state.process.as_mut().unwrap();
            if p.asking { return Err("已有推理要求執行中。".into()); }
            p.asking = true;
            p.evidence.lock().unwrap().private = true;
            (p.port,p.key.clone(),state.generation)
        };
        let result = infer(port,&key,prompt);
        let mut state = self.inner.lock().unwrap();
        if generation != state.generation { return Err("推理已取消。".into()); }
        if let Some(p) = state.process.as_mut() { p.asking = false; }
        if let Err(ref e) = result { self.record(e); }
        result
    }
}

fn infer(port:u16,key:&str,prompt:String) -> Result<Reply,String> {
    let response = client()?.post(format!("http://127.0.0.1:{port}/v1/chat/completions"))
        .bearer_auth(key).timeout(Duration::from_secs(90)).json(&json!({
            "model":"nexaforge-local","messages":[{"role":"user","content":prompt}],
            "stream":false,"max_tokens":128,"temperature":0.3
        })).send().map_err(|e| if e.is_timeout() {"推理逾時。"} else {"本機推理連線中斷。"})?;
    let body = read_json(response)?;
    let text = body["choices"][0]["message"]["content"].as_str().map(str::trim)
        .filter(|s| !s.is_empty()).ok_or("引擎未傳回文字。")?.to_owned();
    let tokens_per_second = body["timings"]["predicted_per_second"].as_f64()
        .filter(|n| n.is_finite() && *n > 0.0).ok_or("引擎未提供實測 Tokens/s。")?;
    Ok(Reply {text,tokens_per_second})
}

use super::{finish_reason, http_error, payload, timing_line};
use serde_json::Value;
use std::{
    sync::{atomic::{AtomicBool, Ordering}, mpsc::{sync_channel, Receiver, RecvTimeoutError, SyncSender, TrySendError}},
    time::Duration,
};

const MAX_EVENT: usize = 1024 * 1024;

enum Event {
    Text(String,bool),
    Timing(String),
    End(Result<String, String>),
}

// b13368 sends one JSON object per SSE event, then a usage event and [DONE].
#[derive(Default)]
struct Decoder {
    line: Vec<u8>,
    data: String,
    finish: Option<String>,
    tokens: Option<u64>,
    visible: bool,
    timing: Option<String>,
}

impl Decoder {
    fn line_end(&mut self, mut emit: impl FnMut(String,bool) -> Result<(),String>, limit:u32)
        -> Result<Option<String>,String>
    {
        let bytes = std::mem::take(&mut self.line);
        let line = std::str::from_utf8(&bytes).map_err(|_| "引擎串流含無效 UTF-8。")?.trim_end_matches('\r');
        if !line.is_empty() {
            if let Some(value) = line.strip_prefix("data:") {
                if self.data.len() + value.len() + 1 > MAX_EVENT { return Err("引擎串流事件過大。".into()); }
                self.data.push_str(value.strip_prefix(' ').unwrap_or(value));
                self.data.push('\n');
            }
            return Ok(None);
        }
        let data = std::mem::take(&mut self.data);
        if data.is_empty() { return Ok(None); }
        if data.trim() == "[DONE]" {
            let reason = self.finish.as_deref().ok_or("引擎串流缺少結束原因。")?;
            let finish = finish_reason(reason,self.tokens,limit)?;
            if finish == "stop" && !self.visible { return Err("引擎未傳回文字。".into()); }
            return Ok(Some(finish));
        }
        let body:Value = serde_json::from_str(&data).map_err(|_| "引擎串流 JSON 格式錯誤。")?;
        if let Some(error) = body.get("error").filter(|v| !v.is_null()) {
            if error.to_string().to_ascii_lowercase().contains("context") {
                return Err("訊息超出模型的上下文限制。".into());
            }
            return Err("引擎在生成途中回報錯誤。".into());
        }
        if let Some(tokens) = body["usage"]["completion_tokens"].as_u64()
            .or_else(|| body["timings"]["predicted_n"].as_u64()) { self.tokens = Some(tokens); }
        if let Some(line) = timing_line(&body["timings"]) { self.timing = Some(line); }
        let choice = &body["choices"][0];
        let delta = &choice["delta"];
        if let Some(reasoning) = ["reasoning_content","reasoning"].iter()
            .find_map(|key| delta[*key].as_str().filter(|s| !s.is_empty())) {
            emit(reasoning.into(),true)?;
        }
        if let Some(text) = choice["delta"]["content"].as_str().filter(|s| !s.is_empty()) {
            self.visible |= !text.trim().is_empty();
            emit(text.into(),false)?;
        }
        if let Some(reason) = choice["finish_reason"].as_str() { self.finish = Some(reason.into()); }
        Ok(None)
    }

    fn feed(&mut self, bytes:&[u8], mut emit:impl FnMut(String,bool)->Result<(),String>,limit:u32)
        -> Result<Option<String>,String>
    {
        for part in bytes.split_inclusive(|b| *b == b'\n') {
            let line = part.strip_suffix(b"\n");
            let fragment = line.unwrap_or(part);
            if self.line.len() + fragment.len() > MAX_EVENT { return Err("引擎串流事件過大。".into()); }
            self.line.extend_from_slice(fragment);
            if line.is_some() {
                if let Some(end) = self.line_end(&mut emit,limit)? { return Ok(Some(end)); }
            }
        }
        Ok(None)
    }
}

async fn receive(port:u16,key:String,request:Value,limit:u32,tx:&SyncSender<Event>) -> Result<String,String> {
    let client = reqwest::Client::builder().no_proxy().redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(2)).timeout(Duration::from_secs(1800)).build()
        .map_err(|_| "無法建立本機推理連線。")?;
    let mut response = client.post(format!("http://127.0.0.1:{port}/v1/chat/completions"))
        .bearer_auth(key).json(&request).send().await.map_err(|_| "無法取得本機引擎回應。")?;
    if !response.status().is_success() {
        let code = response.status().as_u16();
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|_| "無法讀取引擎錯誤。")? {
            bytes.extend_from_slice(&chunk[..chunk.len().min(MAX_EVENT - bytes.len())]);
            if bytes.len() == MAX_EVENT { break; }
        }
        return Err(http_error(code,&bytes));
    }
    let mut decoder = Decoder::default();
    while let Some(chunk) = response.chunk().await.map_err(|_| "本機推理串流中斷。")? {
        let finish = decoder.feed(&chunk, |text,reasoning| tx.try_send(Event::Text(text,reasoning)).map_err(|err| match err {
            TrySendError::Full(_) => "串流接收端處理逾時。".to_string(),
            TrySendError::Disconnected(_) => "串流接收端已關閉。".to_string(),
        }), limit)?;
        if let Some(reason) = finish {
            if let Some(line) = decoder.timing.take() {
                tx.try_send(Event::Timing(line)).map_err(|_| "串流接收端無法接收速度資料。")?;
            }
            return Ok(reason);
        }
    }
    Err("引擎串流在結束前中斷。".into())
}

fn deliver(rx:Receiver<Event>,cancel:&AtomicBool,mut emit:impl FnMut(&str,bool)->Result<(),String>,mut record:impl FnMut(&str)) -> Result<String,String> {
    loop {
        if cancel.load(Ordering::Acquire) { return Ok("cancelled".into()); }
        match rx.recv_timeout(Duration::from_millis(25)) {
            Ok(Event::Text(text,reasoning)) => emit(&text,reasoning)?,
            Ok(Event::Timing(line)) => record(&line),
            Ok(Event::End(result)) => return result,
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => return Err("本機推理工作已中斷。".into()),
        }
    }
}

pub(super) fn run(port:u16,key:&str,messages:Vec<Value>,limit:u32,thinking:bool,cancel:&AtomicBool,emit:impl FnMut(&str,bool)->Result<(),String>,record:impl FnMut(&str)) -> Result<String,String> {
    let request = payload(messages,limit,true,thinking)?;
    let key = key.to_owned();
    let (tx,rx) = sync_channel(1024);
    let worker = tauri::async_runtime::spawn(async move {
        let result = receive(port,key,request,limit,&tx).await;
        // The HTTP response has already been dropped, including on errors.
        let _ = tauri::async_runtime::spawn_blocking(move || tx.send(Event::End(result))).await;
    });
    let result = deliver(rx,cancel,emit,record);
    worker.abort();
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unicode_across_chunks_usage_and_finish() {
        let s = concat!(": ping\r\n\r\n", "data: {\"choices\":[{\"delta\":{\"content\":\"台灣\"}}]}\r\n\r\n",
            "data: {\"choices\":[{\"finish_reason\":\"length\"}]}\n\n",
            "data: {\"usage\":{\"completion_tokens\":2}}\n\n", "data: [DONE]\n\n");
        let mut d = Decoder::default();
        let mut text = String::new();
        let mut finish = None;
        for b in s.as_bytes() {
            finish = d.feed(&[*b],|s,r| {assert!(!r);text.push_str(&s); Ok(())},2).unwrap();
        }
        assert_eq!(text,"台灣");
        assert_eq!(finish.as_deref(),Some("length"));
        assert!(finish_reason("length",Some(2),10).unwrap_err().contains("上下文"));
    }

    #[test]
    fn thinking_budget_can_finish_before_answer() {
        for field in ["reasoning_content","reasoning"] {
            let chunk = serde_json::json!({
                "choices":[{"delta":{(field):"片段"},"finish_reason":"length"}],
                "timings":{"predicted_n":4,"predicted_per_second":12.5,"extra":"忽略"}
            });
            let mut decoder = Decoder::default();
            let mut parts = Vec::new();
            let finish = decoder.feed(format!("data: {chunk}\n\ndata: [DONE]\n\n").as_bytes(),
                |text,is_reasoning| {parts.push((text,is_reasoning)); Ok(())},4).unwrap();
            assert_eq!(finish.as_deref(),Some("length"));
            assert_eq!(parts,vec![("片段".into(),true)]);
            assert_eq!(decoder.timing.as_deref(),Some("predicted_per_second=12.500 predicted_n=4"));
        }
    }

    #[test]
    fn stops_waiting_before_any_token() {
        let (_tx,rx) = sync_channel(1);
        let cancel = AtomicBool::new(false);
        std::thread::scope(|scope| {
            scope.spawn(|| {std::thread::sleep(Duration::from_millis(40));cancel.store(true,Ordering::Release);});
            assert_eq!(deliver(rx,&cancel,|_,_| panic!(),|_| {}).unwrap(),"cancelled");
        });
    }

    #[test]
    fn missing_finish_and_server_errors_are_errors() {
        for data in ["data: [DONE]\n\n","data: {\"error\":{\"type\":\"exceed_context_size_error\"}}\n\n"] {
            assert!(Decoder::default().feed(data.as_bytes(),|_,_| Ok(()),4).is_err());
        }
    }

    #[test]
    fn cancelling_live_http_stream_closes_socket_after_first_delta() {
        use std::{io::{Read,Write},net::TcpListener,thread};
        let listener = TcpListener::bind(("127.0.0.1",0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = thread::spawn(move || {
            let (mut socket,_) = listener.accept().unwrap();
            socket.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
            let mut bytes = [0;4096];
            assert!(socket.read(&mut bytes).unwrap() > 0);
            socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\ndata: {\"choices\":[{\"delta\":{\"content\":\"hello\"}}]}\n\n").unwrap();
            loop {
                match socket.read(&mut bytes) {
                    Ok(0) => break,
                    Ok(_) => continue,
                    Err(e) if e.kind() == std::io::ErrorKind::ConnectionReset => break,
                    Err(e) => panic!("stream remained open: {e}"),
                }
            }
        });
        let cancel = AtomicBool::new(false);
        let result = run(port,"local",vec![serde_json::json!({"role":"user","content":"ping"})],8,false,&cancel,|text,r| {
            assert_eq!(text,"hello");
            assert!(!r);
            cancel.store(true,Ordering::Release);
            Ok(())
        },|_| {});
        assert_eq!(result.unwrap(),"cancelled");
        server.join().unwrap();
    }
}

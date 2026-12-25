use crate::{engines::{catalog::Model, Shared}, hardware};
use serde_json::json;
use std::{path::Path, sync::atomic::{AtomicBool, Ordering}, thread, time::Duration};

const CONTEXT: u32 = 8192;
const LIMIT: u32 = 2048;
const CANCELLED: &str = "本機推理已中斷。";

fn same_path(a: &Path, b: &Path) -> bool {
    a == b || a.to_string_lossy().replace('/', "\\")
        .eq_ignore_ascii_case(&b.to_string_lossy().replace('/', "\\"))
}

fn dense_layers(model: &Model, free: f64) -> Result<Option<u32>, String> {
    // Match Manager::start's layer estimate and leave room for concurrent GPU usage.
    let weights = model.size_bytes.saturating_sub(model.lazy_bytes) as f64 / 1073741824.0 * 1.05;
    let overhead = 1.25 + 1.2 + 1.5;
    if !free.is_finite() || weights <= 0.0 {
        return Err("無法估算模型所需的顯示記憶體。".into());
    }
    if weights + overhead <= free {
        return Ok(None);
    }
    let total = model.layers.filter(|&n| n > 1).ok_or("顯示記憶體不足，且模型層數不足以安排分載。")?;
    let layers = ((free - overhead) / weights * f64::from(total)).floor() as u32;
    if layers == 0 {
        return Err("可用顯示記憶體不足以載入任何一層模型。".into());
    }
    Ok(Some(layers.min(total - 1)))
}

fn load(m: &Shared, model: Model, restart: bool, cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::Acquire) { return Err(CANCELLED.into()); }
    if restart {
        m.stop()?;
    }
    if cancel.load(Ordering::Acquire) { return Err(CANCELLED.into()); }
    let automatic = model.moe && model.layers.is_some_and(|layers| layers > 0);
    let layers = if automatic { None } else {
        let free = hardware::snapshot()?.vram_free.ok_or("無法取得可用顯示記憶體。")?;
        dense_layers(&model, free)?
    };
    if cancel.load(Ordering::Acquire) { return Err(CANCELLED.into()); }
    let result = thread::scope(|scope| {
        let (finished, wait) = std::sync::mpsc::channel();
        scope.spawn(move || {
            let mut interrupted = false;
            while let Err(std::sync::mpsc::RecvTimeoutError::Timeout) = wait.recv_timeout(Duration::from_millis(25)) {
                if cancel.load(Ordering::Acquire) {
                    m.cancelled.store(true, Ordering::Release);
                    // Cover cancellation during verification and the race just
                    // before start_config creates the subprocess.
                    if !interrupted || m.runtime.status().pid.is_some() {
                        let _ = m.stop();
                        interrupted = true;
                    }
                }
            }
        });
        let result = m.start(model.path, false, CONTEXT, layers, None, automatic);
        let _ = finished.send(());
        result
    });
    if cancel.load(Ordering::Acquire) {
        m.stop()?;
        return Err(CANCELLED.into());
    }
    result
}

pub fn infer(m: &Shared, model: &str, system: &str, prompt: &str, cancel: &AtomicBool) -> Result<String, String> {
    let _guard = m.exclusive.try_lock().map_err(|_| "另一項推理工作正在執行。")?;
    let Some(_gpu)=m.wait_gpu(cancel,|| {})? else {return Err(CANCELLED.into())};
    m.cancelled.store(false, Ordering::Release);
    let library = m.library()?;
    let model = library.models.into_iter().find(|m| same_path(&m.path, Path::new(model)))
        .ok_or("選定的模型已不在本機模型清單，請重新選擇。")?;
    let status = m.runtime.status();
    if status.state != "ready" || status.context != CONTEXT
        || !status.model_path.as_deref().is_some_and(|path| same_path(path, &model.path))
    {
        load(m, model, status.pid.is_some(), cancel)?;
    }
    let messages = vec![json!({"role":"system","content":system}), json!({"role":"user","content":prompt})];
    let mut answer = String::new();
    let result = m.runtime.stream(messages, LIMIT, false, cancel, |text, reasoning| {
        if !reasoning { answer.push_str(text); }
        Ok(())
    });
    if cancel.load(Ordering::Acquire) || result.as_deref() == Ok("cancelled") {
        return Err(CANCELLED.into());
    }
    if result?=="length" { return Err("本機模型已達回覆上限，請縮小查詢或分項提問。".into()); }
    if answer.trim().is_empty() { return Err("本機模型沒有傳回正式回答。".into()); }
    Ok(answer)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gemma() -> Model {
        Model {
            name: "Gemma".into(), path: r"E:\models\gemma.gguf".into(),
            size_bytes: 6_975_879_296, layers: Some(48), thinking: false, moe: false,
            estimated_gib: 0.0, parts: vec![], lazy_bytes: 0, expert_bytes: 0,
        }
    }

    #[test]
    fn dense_model_selects_full_or_partial_layers_from_free_vram() {
        let model = gemma();
        assert_eq!(dense_layers(&model, 12.0), Ok(None));
        assert_eq!(dense_layers(&model, 8.5), Ok(Some(32)));
        assert!(dense_layers(&model, 3.0).is_err());
    }

    #[test]
    fn matches_catalog_paths_using_windows_case_and_separator_rules() {
        assert!(same_path(Path::new(r"E:\models\gemma.gguf"), Path::new("e:/Models/Gemma.gguf")));
        assert!(!same_path(Path::new(r"E:\models\gemma.gguf"), Path::new("e:/other/Gemma.gguf")));
    }

    #[test]
    fn cancellation_before_work_releases_the_exclusive_lock() {
        let manager = crate::engines::Manager::new(std::env::temp_dir().join("nexaforge-agent-model-test"));
        let cancel = AtomicBool::new(true);
        assert_eq!(infer(&manager, "", "", "", &cancel).unwrap_err(), CANCELLED);
        assert!(manager.exclusive.try_lock().is_ok());
    }
}

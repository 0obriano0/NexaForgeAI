mod director;
mod team;
mod vision;
mod inventory;
mod studio;
mod studio_install;
mod studio_process;
mod knowledge;
mod runner;
mod agent;
mod patches;
mod propose;
mod agent_model;
mod workspace;
mod documents;
mod attachments;
mod store;
mod chat;
mod backup;
mod library_tools;
mod conversations;
mod engines;
mod hardware;
use engines::{Shared, runtime, catalog};
mod settings;

use std::path::PathBuf;
use tauri::{Manager, State};
use tauri_plugin_dialog::{DialogExt, FilePath};


async fn background<T, F>(work: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, String> + Send + 'static,
{
    tauri::async_runtime::spawn_blocking(work).await
        .map_err(|_| "背景工作中斷，請重新嘗試。".to_string())?
        .inspect_err(|_| eprintln!("[NexaForge] local operation failed"))
}

#[tauri::command]
async fn hardware_snapshot(state:State<'_,Shared>) -> Result<hardware::Snapshot, String> {
    operation(state, |_| hardware::snapshot()).await
}

#[tauri::command]
async fn load_settings(state: State<'_, Shared>) -> Result<settings::Settings, String> {
    operation(state, move |m| settings::load(&m.db)).await
}

#[tauri::command]
async fn save_settings(state: State<'_, Shared>, settings: settings::Settings) -> Result<settings::Settings, String> {
    operation(state, move |m| settings::save(&m.db, settings)).await
}

#[tauri::command]
async fn default_model_dir() -> Result<String, String> {
    background(|| Ok(settings::Settings::default().model_dir)).await
}

#[tauri::command]
async fn choose_folder(state:State<'_,Shared>,window: tauri::WebviewWindow, current: String) -> Result<Option<String>, String> {
    operation(state, move |_| {
        let mut picker = window.dialog().file().set_parent(&window).set_title("選擇資料夾");
        // Do not pass an arbitrary typed UNC path to the Windows shell.
        let path = PathBuf::from(&current);
        if hardware::fixed_drives().iter().any(|drive| path.starts_with(drive)) && path.is_dir() {
            picker = picker.set_directory(path);
        }
        match picker.blocking_pick_folder() {
            None => Ok(None),
            Some(FilePath::Path(path)) => path.into_os_string().into_string()
                .map(Some).map_err(|_| "無法讀取所選資料夾的名稱。".into()),
            Some(_) => Err("請選擇本機資料夾。".into()),
        }
    }).await
}

async fn operation<T:Send+'static>(
    state:State<'_,Shared>, work:impl FnOnce(&Shared)->Result<T,String>+Send+'static
)->Result<T,String>{
    let manager=state.inner().clone();
    background(move ||work(&manager).inspect_err(|err|manager.runtime.record(err))).await
}

#[tauri::command]
async fn engine_info(state:State<'_,Shared>)->Result<engines::EngineInfo,String>{
    operation(state,|m|m.info(None)).await
}
#[tauri::command]
async fn engine_import(state:State<'_,Shared>,dir:PathBuf)->Result<engines::EngineInfo,String>{
    operation(state,move|m|m.info(Some(dir))).await
}
#[tauri::command]
async fn model_list(state:State<'_,Shared>)->Result<engines::Library,String>{
    operation(state,|m|m.library()).await
}
#[tauri::command]
async fn pick_gguf(state:State<'_,Shared>,window:tauri::WebviewWindow)->Result<Option<catalog::Model>,String>{
    operation(state,move|m|{
        let picker=window.dialog().file().set_parent(&window).set_title("匯入 GGUF 模型").add_filter("GGUF",&["gguf"]);
        match picker.blocking_pick_file(){
            None=>Ok(None),
            Some(FilePath::Path(path))=>m.pick(path).map(Some),
            Some(_)=>Err("請選擇本機 GGUF。".into())
        }
    }).await
}
#[tauri::command]
async fn engine_start(state:State<'_,Shared>,path:PathBuf,restart:bool,context:u32,layers:Option<u32>,cpu_moe:Option<u32>,automatic:Option<bool>)->Result<(),String>{
    operation(state,move|m|{
        let _lock=m.exclusive.try_lock().map_err(|_|"已有推理工作執行中。")?;
        let _gpu=m.gpu.try_lock().map_err(|_|"創作工作室正在使用顯示卡，請待完成後再試。")?;
        m.cancelled.store(false,std::sync::atomic::Ordering::Release);
        m.start(path,restart,context,layers,cpu_moe,automatic.unwrap_or(false))
    }).await
}
#[tauri::command]
async fn engine_stop(state:State<'_,Shared>)->Result<(),String>{
    operation(state,|m|{m.cancelled.store(true,std::sync::atomic::Ordering::Release);m.stop()}).await
}
#[tauri::command]
async fn engine_status(state:State<'_,Shared>)->Result<runtime::Status,String>{
    operation(state,|m|Ok(m.runtime.status())).await
}
#[tauri::command]
async fn engine_ask(state:State<'_,Shared>,prompt:String,system:String,limit:u32)->Result<runtime::Reply,String>{
    operation(state,move|m|{
        let _lock=m.exclusive.try_lock().map_err(|_|"已有推理工作執行中。")?;
        let _gpu=m.gpu.try_lock().map_err(|_|"創作工作室正在使用顯示卡，請待完成後再試。")?;
        m.runtime.test(prompt,system,limit)
    }).await
}
#[tauri::command]
async fn engine_logs(state:State<'_,Shared>)->Result<Vec<String>,String>{
    operation(state,|m|Ok(m.runtime.logs())).await
}

fn activate_main(app: &tauri::AppHandle, testing: bool) -> tauri::Result<()> {
    // If setup is still pending, it will show the initial window itself.
    if let Some(window) = app.get_webview_window("main") {
        // A hidden smoke test must not take focus on the user's desktop.
        if testing && !window.is_visible()? {
            return Ok(());
        }
        if window.is_minimized()? {
            window.unminimize()?;
        }
        window.show()?;
        window.set_focus()?;
    }
    Ok(())
}

pub fn run() {
    let testing = std::env::var("NEXA_AUTOMATION").as_deref() == Ok("1")
        && (cfg!(debug_assertions) || std::env::args_os().any(|s| s == "--smoke-test"));
    let mut context = tauri::generate_context!();
    if testing {
        // Never notify a user's live window while running an isolated smoke test.
        context.config_mut().identifier.push_str(".smoke");
    }
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(move |app, _, _| {
            if let Err(error) = activate_main(app, testing) {
                eprintln!("[NexaForge] 無法喚回主視窗：{error}");
            }
        }))
        .plugin(tauri_plugin_dialog::init())
        .setup(move |app| {
            let mut folder = app.path().app_local_data_dir()?;
            if testing {
                folder = folder.join("smoke-tests");
            }
            std::fs::create_dir_all(&folder)?;
            let manager=engines::Manager::new(folder.clone());
            let chats=folder.join("chats.sqlite3");
            if let Err(e)=chat::init(&chats).and_then(|_|backup::daily(&chats)){
                manager.runtime.record(&e);
                *manager.backup_error.lock().unwrap()=Some(e);
            }
            app.manage(studio::Studio::new(testing));
            app.manage(team::TeamState::default());
            app.manage(store::Store::new(&folder, manager.clone()));
            app.manage(attachments::Drops::default());
            app.manage(agent::Agent::new(folder.clone()));
            app.manage(manager);
            if !testing {
                app.get_webview_window("main").ok_or("main window missing")?.show()?;
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            team::team_list,team::team_create,team::team_action,
            inventory::installed_inventory,vision::vision_info,vision::vision_ask,
            studio::studio_status,studio::studio_busy,studio::studio_cancel,studio::studio_setup,
            studio::studio_submit,studio::studio_media,studio::studio_delete,studio::studio_import,studio::studio_export,studio::studio_rewrite,
            store::store_home,store::store_online,store::store_search,
            store::store_download,store::store_status,store::store_action,
            hardware_snapshot, load_settings, save_settings, default_model_dir, choose_folder,
            library_tools::chat_export,library_tools::backup_list,library_tools::backup_restore,
            conversations::chat_nodes,conversations::chat_preferences,conversations::chat_put,
            conversations::chat_messages,conversations::chat_remove,conversations::chat_search,
            knowledge::kb_list, knowledge::kb_create, knowledge::kb_import, knowledge::kb_refresh, knowledge::kb_fixture,
            agent::agent_status, agent::agent_pick, agent::agent_begin, agent::agent_control, agent::agent_fixture,
            attachments::attachment_pick, attachments::attachment_drop, attachments::attachment_fixture,
            conversations::chat_fork,
            conversations::chat_send,conversations::chat_cancel,
            engine_info,engine_import,model_list,pick_gguf,engine_start,engine_stop,engine_status,engine_ask,engine_logs
        ])
        .on_webview_event(|webview,event| {
            if let tauri::WebviewEvent::DragDrop(tauri::DragDropEvent::Drop{paths,..})=event {
                if webview.label()=="main" {
                    webview.state::<attachments::Drops>().accept(paths);
                }
            }
        })
        .on_window_event(|window,event| {
            if let tauri::WindowEvent::DragDrop(tauri::DragDropEvent::Drop{paths,..})=event {
                if window.label()=="main" {
                    window.state::<attachments::Drops>().accept(paths);
                }
            }
            if matches!(event,tauri::WindowEvent::Destroyed) && window.label()=="main" {
                if let Some(t)=window.try_state::<team::TeamState>() { t.shutdown(); }
                if let Some(s)=window.try_state::<std::sync::Arc<studio::Studio>>() { s.shutdown(); }
                if let Some(manager)=window.try_state::<Shared>() { let _=manager.stop(); }
            }
        })
        .run(context)
        .expect("無法啟動 NexaForge AI");
}

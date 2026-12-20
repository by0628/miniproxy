#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod api;
mod config;
mod mihomo;
mod sysproxy;

use mihomo::MihomoProcess;
use serde::Serialize;
use std::sync::{Arc, Mutex, OnceLock};
use sysproxy::ProxyBackup;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, TrayIconBuilder, TrayIconEvent};
use tauri::{Manager, RunEvent, State};
use windows_sys::Win32::System::Console::SetConsoleCtrlHandler;

static GLOBAL_BACKUP: OnceLock<Arc<Mutex<Option<ProxyBackup>>>> = OnceLock::new();

pub struct AppState {
    pub process: Mutex<Option<MihomoProcess>>,
    pub proxy_backup: Arc<Mutex<Option<ProxyBackup>>>,
    pub proxy_enabled: Mutex<bool>,
    pub controller: String,
    pub secret: String,
}

#[derive(Serialize)]
struct InitState {
    subscription_url: String,
    has_config: bool,
    running: bool,
    proxy_enabled: bool,
}

fn cleanup_proxy(backup: &Arc<Mutex<Option<ProxyBackup>>>) {
    // backup 为 None = 从未接管系统代理，直接返回，
    // 不要动用户现有的代理设置（例如 FlClash）。
    let guard = backup.lock().ok().and_then(|g| g.clone());
    if guard.is_none() {
        return;
    }
    sysproxy::restore_system_proxy(guard.as_ref());
}

/// 内核是否在跑；若进程已死，顺手清掉句柄以便下次重新拉起。
fn kernel_running(state: &AppState) -> bool {
    if let Ok(mut guard) = state.process.lock() {
        let alive = match guard.as_mut() {
            Some(proc) => proc.is_alive(),
            None => return false,
        };
        if alive {
            return true;
        }
        guard.take();
    }
    false
}

unsafe extern "system" fn console_ctrl_handler(_ctrl_type: u32) -> i32 {
    if let Some(b) = GLOBAL_BACKUP.get() {
        cleanup_proxy(b);
    }
    0
}

#[tauri::command]
fn get_init_state(state: State<'_, AppState>) -> InitState {
    let meta = config::load_meta();
    let has_config = config::config_path().map(|p| p.exists()).unwrap_or(false);
    let running = kernel_running(&state);
    let proxy_enabled = state.proxy_enabled.lock().map(|g| *g).unwrap_or(false);
    InitState {
        subscription_url: meta.subscription_url,
        has_config,
        running,
        proxy_enabled,
    }
}

#[tauri::command]
async fn update_subscription(state: State<'_, AppState>, url: String) -> Result<(), String> {
    let path = config::config_path()?;
    config::update_subscription(&url, &path, &state.secret).await?;
    let mut meta = config::load_meta();
    meta.subscription_url = url.trim().to_string();
    let _ = config::save_meta(&meta);

    // 若内核正在运行，直接热重载新配置
    let is_running = kernel_running(&state);
    if is_running {
        api::reload_config_api(&state.controller, &state.secret, &path.to_string_lossy()).await?;
    }
    Ok(())
}

#[tauri::command]
async fn toggle_proxy(state: State<'_, AppState>, enable: bool) -> Result<bool, String> {
    if enable {
        let cfg_dir = config::app_data_dir()?;
        let cfg_file = config::config_path()?;
        if !cfg_file.exists() {
            return Err("请先导入并刷新机场订阅链接".into());
        }

        // 同步已有配置的端口/secret（兼容旧版本 7890/9090 + 空 secret 的配置）
        config::normalize_existing_config(&cfg_file, &state.secret)?;

        // 内核死了（崩溃/被杀）就清掉旧句柄重新拉起，不能只看句柄是否存在
        if !kernel_running(&state) {
            let exe = MihomoProcess::find_binary()?;
            let child = MihomoProcess::spawn(&exe, &cfg_dir, &cfg_file)
                .map_err(|e| format!("启动 mihomo.exe 失败: {e}"))?;
            if let Ok(mut guard) = state.process.lock() {
                *guard = Some(child);
            }
            if let Err(e) = api::wait_controller_ready(&state.controller, &state.secret).await {
                // controller 没起来：清掉进程句柄，下次开启重新 spawn
                if let Ok(mut guard) = state.process.lock() {
                    guard.take();
                }
                return Err(e);
            }
        }

        // 先快照原始系统代理，再写入本地混合端口；
        // 快照失败就不接管，避免退出时无从恢复、误关用户原有代理。
        if let Ok(mut b) = state.proxy_backup.lock() {
            if b.is_none() {
                *b = Some(
                    sysproxy::backup_current()
                        .map_err(|e| format!("读取当前系统代理失败: {e}"))?,
                );
            }
        }
        let host_port = format!("127.0.0.1:{}", config::MIXED_PORT);
        sysproxy::set_system_proxy(&host_port)
            .map_err(|e| format!("设置系统代理失败: {e}"))?;

        if let Ok(mut flag) = state.proxy_enabled.lock() {
            *flag = true;
        }
        Ok(true)
    } else {
        cleanup_proxy(&state.proxy_backup);
        if let Ok(mut b) = state.proxy_backup.lock() {
            *b = None;
        }
        if let Ok(mut flag) = state.proxy_enabled.lock() {
            *flag = false;
        }
        Ok(false)
    }
}

fn main() {
    let backup = Arc::new(Mutex::new(None));
    let _ = GLOBAL_BACKUP.set(backup.clone());
    let panic_backup = backup.clone();

    std::panic::set_hook(Box::new(move |info| {
        cleanup_proxy(&panic_backup);
        eprintln!("panic: {info}");
    }));

    unsafe {
        SetConsoleCtrlHandler(Some(console_ctrl_handler), 1);
    }

    let controller = format!("http://{}", config::CONTROLLER_ADDR);
    let secret = config::load_or_create_secret();
    let traffic_secret = secret.clone();

    tauri::Builder::default()
        .manage(AppState {
            process: Mutex::new(None),
            proxy_backup: backup.clone(),
            proxy_enabled: Mutex::new(false),
            controller: controller.clone(),
            secret,
        })
        .setup(move |app| {
            // 系统托盘：点击显示窗口，菜单支持退出
            let show_i = MenuItem::with_id(app, "show", "显示窗口", true, None::<&str>)?;
            let quit_i = MenuItem::with_id(app, "quit", "退出并恢复网络", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&show_i, &quit_i])?;

            let _tray = TrayIconBuilder::new()
                .icon(app.default_window_icon().unwrap().clone())
                .show_menu_on_left_click(false)
                .menu(&menu)
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "show" => {
                        if let Some(win) = app.get_webview_window("main") {
                            let _ = win.show();
                            let _ = win.set_focus();
                        }
                    }
                    "quit" => {
                        app.exit(0);
                    }
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        ..
                    } = event
                    {
                        if let Some(win) = tray.app_handle().get_webview_window("main") {
                            let _ = win.show();
                            let _ = win.set_focus();
                        }
                    }
                })
                .build(app)?;

            // 启动网速监听流
            api::spawn_traffic_loop(app.handle().clone(), controller.clone(), traffic_secret);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_init_state,
            update_subscription,
            toggle_proxy,
            api::get_proxy_group,
            api::test_all_delays,
            api::switch_proxy,
            api::select_fastest_and_switch,
        ])
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(|app, event| {
            if matches!(event, RunEvent::Exit | RunEvent::ExitRequested { .. }) {
                let state = app.state::<AppState>();
                cleanup_proxy(&state.proxy_backup);
                if let Ok(mut proc_guard) = state.process.lock() {
                    proc_guard.take();
                };
            }
        });
}

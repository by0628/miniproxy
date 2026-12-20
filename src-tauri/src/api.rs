use crate::AppState;
use futures::{future::join_all, StreamExt};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;
use tauri::{AppHandle, Emitter, State};
use tokio::sync::Semaphore;

const TEST_URL: &str = "http://www.gstatic.com/generate_204";
const TEST_TIMEOUT_MS: u64 = 5000;
const MAX_CONCURRENCY: usize = 6;

#[derive(Serialize, Clone)]
pub struct LatencyUpdate {
    pub name: String,
    pub delay: Option<u32>,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct TrafficTick {
    pub up: u64,
    pub down: u64,
}

#[derive(Serialize, Clone)]
pub struct GroupSnapshot {
    pub group: String,
    pub current: String,
    pub nodes: Vec<String>,
}

#[derive(Deserialize)]
struct DelayResponse {
    delay: u32,
}

#[derive(Deserialize)]
struct ProxiesResponse {
    proxies: HashMap<String, ProxyItem>,
}

#[derive(Deserialize)]
struct ProxyItem {
    #[serde(rename = "type")]
    kind: String,
    now: Option<String>,
    all: Option<Vec<String>>,
}

pub fn build_client(secret: &str, timeout_ms: u64) -> Result<reqwest::Client, String> {
    let mut headers = reqwest::header::HeaderMap::new();
    if !secret.is_empty() {
        let val = format!("Bearer {secret}")
            .parse()
            .map_err(|e: reqwest::header::InvalidHeaderValue| e.to_string())?;
        headers.insert(reqwest::header::AUTHORIZATION, val);
    }
    reqwest::Client::builder()
        .default_headers(headers)
        .timeout(std::time::Duration::from_millis(timeout_ms))
        .build()
        .map_err(|e| e.to_string())
}

pub async fn wait_controller_ready(controller: &str, secret: &str) -> Result<(), String> {
    let client = build_client(secret, 1500)?;
    let url = format!("{controller}/version");
    for _ in 0..25 {
        if let Ok(r) = client.get(&url).send().await {
            if r.status().is_success() {
                return Ok(());
            }
        }
        tokio::time::sleep(std::time::Duration::from_millis(120)).await;
    }
    Err("Mihomo 内核启动超时".into())
}

pub async fn reload_config_api(controller: &str, secret: &str, path: &str) -> Result<(), String> {
    let client = build_client(secret, 5000)?;
    let url = format!("{controller}/configs?force=true");
    client
        .put(url)
        .json(&serde_json::json!({ "path": path }))
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(|e| format!("热重载配置失败: {e}"))?;
    Ok(())
}

/// 后台读取 Mihomo /traffic 流并实时推送网速到前端
pub fn spawn_traffic_loop(app: AppHandle, controller: String, secret: String) {
    tauri::async_runtime::spawn(async move {
        let url = format!("{controller}/traffic");
        loop {
            let Ok(client) = reqwest::Client::builder().build() else {
                break;
            };
            let mut req = client.get(&url);
            if !secret.is_empty() {
                req = req.bearer_auth(&secret);
            }
            if let Ok(resp) = req.send().await {
                if resp.status().is_success() {
                    let mut stream = resp.bytes_stream();
                    let mut buf = String::new();
                    while let Some(Ok(chunk)) = stream.next().await {
                        if let Ok(text) = std::str::from_utf8(&chunk) {
                            buf.push_str(text);
                            while let Some(idx) = buf.find('\n') {
                                let line = buf[..idx].trim().to_string();
                                buf = buf[idx + 1..].to_string();
                                if let Ok(tick) = serde_json::from_str::<TrafficTick>(&line) {
                                    let _ = app.emit("traffic-update", &tick);
                                }
                            }
                        }
                    }
                }
            }
            tokio::time::sleep(std::time::Duration::from_millis(1200)).await;
        }
    });
}

#[tauri::command]
pub async fn get_proxy_group(state: State<'_, AppState>) -> Result<GroupSnapshot, String> {
    let client = build_client(&state.secret, 4000)?;
    let url = format!("{}/proxies", state.controller);
    let data: ProxiesResponse = client
        .get(url)
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(|e| format!("拉取节点列表失败: {e}"))?
        .json()
        .await
        .map_err(|e| format!("解析节点列表失败: {e}"))?;

    // 优先选 GLOBAL 以外节点最多的 Selector 策略组
    let preferred = ["PROXY", "Proxy", "节点选择", "手动切换"];
    let mut chosen: Option<(String, ProxyItem)> = None;

    for key in preferred {
        if let Some(item) = data.proxies.get(key) {
            if item.kind.eq_ignore_ascii_case("Selector") {
                if let Some(all) = &item.all {
                    if !all.is_empty() {
                        chosen = Some((
                            key.to_string(),
                            ProxyItem {
                                kind: item.kind.clone(),
                                now: item.now.clone(),
                                all: Some(all.clone()),
                            },
                        ));
                        break;
                    }
                }
            }
        }
    }

    if chosen.is_none() {
        let mut selectors: Vec<(String, &ProxyItem)> = data
            .proxies
            .iter()
            .filter(|(k, v)| {
                k.as_str() != "GLOBAL"
                    && v.kind.eq_ignore_ascii_case("Selector")
                    && v.all.as_ref().map(|a| !a.is_empty()).unwrap_or(false)
            })
            .map(|(k, v)| (k.clone(), v))
            .collect();
        selectors.sort_by_key(|(_, v)| std::cmp::Reverse(v.all.as_ref().map(|a| a.len()).unwrap_or(0)));
        if let Some((k, v)) = selectors.into_iter().next() {
            chosen = Some((
                k,
                ProxyItem {
                    kind: v.kind.clone(),
                    now: v.now.clone(),
                    all: v.all.clone(),
                },
            ));
        }
    }

    let (group, item) = chosen.ok_or_else(|| "未找到可用的 Selector 策略组".to_string())?;
    let all_nodes = item.all.unwrap_or_default();
    let current = item.now.unwrap_or_default();

    // 过滤掉 DIRECT / REJECT 这种内置伪节点（保留纯代理节点）
    let nodes: Vec<String> = all_nodes
        .into_iter()
        .filter(|n| n != "DIRECT" && n != "REJECT" && n != "COMPATIBLE")
        .collect();

    Ok(GroupSnapshot {
        group,
        current,
        nodes,
    })
}

async fn test_single(client: &reqwest::Client, controller: &str, name: &str) -> Option<u32> {
    let encoded = urlencoding::encode(name);
    let url = format!(
        "{controller}/proxies/{encoded}/delay?timeout={TEST_TIMEOUT_MS}&url={}",
        urlencoding::encode(TEST_URL)
    );
    let resp = client.get(url).send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    resp.json::<DelayResponse>().await.ok().map(|r| r.delay)
}

#[tauri::command]
pub async fn test_all_delays(
    app: AppHandle,
    state: State<'_, AppState>,
    nodes: Vec<String>,
) -> Result<Vec<LatencyUpdate>, String> {
    let client = build_client(&state.secret, TEST_TIMEOUT_MS + 1000)?;
    let controller = state.controller.clone();
    let sem = Arc::new(Semaphore::new(MAX_CONCURRENCY));

    let tasks = nodes.into_iter().map(|name| {
        let client = client.clone();
        let controller = controller.clone();
        let sem = sem.clone();
        let app = app.clone();
        async move {
            let _permit = sem.acquire_owned().await.ok();
            let delay = test_single(&client, &controller, &name).await;
            let result = LatencyUpdate { name, delay };
            let _ = app.emit("latency-update", &result);
            result
        }
    });

    Ok(join_all(tasks).await)
}

#[tauri::command]
pub async fn switch_proxy(
    state: State<'_, AppState>,
    group: String,
    name: String,
) -> Result<(), String> {
    let client = build_client(&state.secret, 4000)?;
    let encoded_group = urlencoding::encode(&group);
    let url = format!("{}/proxies/{encoded_group}", state.controller);

    client
        .put(url)
        .json(&serde_json::json!({ "name": name }))
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(|e| format!("热切换失败: {e}"))?;

    Ok(())
}

#[tauri::command]
pub async fn select_fastest_and_switch(
    app: AppHandle,
    state: State<'_, AppState>,
    group: String,
    nodes: Vec<String>,
) -> Result<Option<LatencyUpdate>, String> {
    let results = test_all_delays(app, state.clone(), nodes).await?;
    let fastest = results
        .into_iter()
        .filter_map(|r| r.delay.map(|d| (d, r)))
        .min_by_key(|(d, _)| *d)
        .map(|(_, r)| r);

    if let Some(ref best) = fastest {
        switch_proxy(state, group, best.name.clone()).await?;
    }
    Ok(fastest)
}

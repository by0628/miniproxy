use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

pub const MIXED_PORT: u16 = 17890;
pub const CONTROLLER_ADDR: &str = "127.0.0.1:19090";

#[derive(Serialize, Deserialize, Default, Clone)]
pub struct AppMeta {
    pub subscription_url: String,
    pub last_updated: Option<String>,
}

pub fn app_data_dir() -> Result<PathBuf, String> {
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .ok_or_else(|| "无法读取 APPDATA 环境变量".to_string())?;
    let dir = base.join("miniproxy");
    fs::create_dir_all(&dir).map_err(|e| format!("创建数据目录失败: {e}"))?;
    Ok(dir)
}

pub fn config_path() -> Result<PathBuf, String> {
    Ok(app_data_dir()?.join("config.yaml"))
}

pub fn meta_path() -> Result<PathBuf, String> {
    Ok(app_data_dir()?.join("meta.json"))
}

pub fn load_meta() -> AppMeta {
    let Ok(path) = meta_path() else {
        return AppMeta::default();
    };
    fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn secret_path() -> Result<PathBuf, String> {
    Ok(app_data_dir()?.join("secret.txt"))
}

fn generate_secret() -> String {
    use rand::RngCore;
    let mut buf = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut buf);
    buf.iter().map(|b| format!("{b:02x}")).collect()
}

/// 读取本地持久化的 controller secret；不存在则生成随机值存下。
/// secret 不为空，避免本机其他程序无鉴权调用 mihomo controller。
pub fn load_or_create_secret() -> String {
    if let Ok(path) = secret_path() {
        if let Ok(existing) = fs::read_to_string(&path) {
            let existing = existing.trim().to_string();
            if existing.len() >= 32 {
                return existing;
            }
        }
        let secret = generate_secret();
        let _ = fs::write(&path, &secret);
        return secret;
    }
    generate_secret()
}

/// 把已有 config.yaml 的端口/controller/secret 同步为当前值
/// （旧版本配置是 7890/9090 + 空 secret，不同步会连不上内核）。
pub fn normalize_existing_config(path: &Path, secret: &str) -> Result<(), String> {
    let body = fs::read_to_string(path).map_err(|e| format!("读取配置失败: {e}"))?;
    let mut doc: serde_yaml::Value =
        serde_yaml::from_str(&body).map_err(|e| format!("YAML 解析失败: {e}"))?;
    let map = doc
        .as_mapping_mut()
        .ok_or_else(|| "配置根节点不是 YAML Mapping".to_string())?;
    apply_local_overrides(map, secret);
    let normalized =
        serde_yaml::to_string(&doc).map_err(|e| format!("序列化 YAML 失败: {e}"))?;
    let tmp_path = path.with_extension("yaml.tmp");
    fs::write(&tmp_path, normalized).map_err(|e| format!("写入临时文件失败: {e}"))?;
    fs::rename(&tmp_path, path).map_err(|e| format!("替换配置失败: {e}"))?;
    Ok(())
}

fn apply_local_overrides(map: &mut serde_yaml::Mapping, secret: &str) {
    map.insert(
        serde_yaml::Value::String("mixed-port".into()),
        serde_yaml::Value::Number(MIXED_PORT.into()),
    );
    map.insert(
        serde_yaml::Value::String("allow-lan".into()),
        serde_yaml::Value::Bool(false),
    );
    map.insert(
        serde_yaml::Value::String("external-controller".into()),
        serde_yaml::Value::String(CONTROLLER_ADDR.into()),
    );
    map.insert(
        serde_yaml::Value::String("secret".into()),
        serde_yaml::Value::String(secret.into()),
    );
}

pub fn save_meta(meta: &AppMeta) -> Result<(), String> {
    let path = meta_path()?;
    let text = serde_json::to_string_pretty(meta).map_err(|e| e.to_string())?;
    fs::write(path, text).map_err(|e| e.to_string())
}

/// 下载并校验机场 YAML，强制写入本地控制端口与混合端口，失败时保留旧配置不覆盖
pub async fn update_subscription(url: &str, target: &Path, secret: &str) -> Result<(), String> {
    let trimmed = url.trim();
    if !trimmed.starts_with("http://") && !trimmed.starts_with("https://") {
        return Err("请输入有效的 http/https 订阅链接".into());
    }

    let client = reqwest::Client::builder()
        .user_agent("clash.meta/1.19")
        .timeout(std::time::Duration::from_secs(20))
        .build()
        .map_err(|e| e.to_string())?;

    let body = client
        .get(trimmed)
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(|e| format!("订阅拉取失败: {e}"))?
        .text()
        .await
        .map_err(|e| format!("读取响应失败: {e}"))?;

    let mut doc: serde_yaml::Value = serde_yaml::from_str(&body)
        .map_err(|e| format!("YAML 解析失败（已保留旧配置）: {e}"))?;

    let map = doc
        .as_mapping_mut()
        .ok_or_else(|| "配置根节点不是 YAML Mapping（已保留旧配置）".to_string())?;

    let has_proxies = map.contains_key(serde_yaml::Value::String("proxies".into()));
    let has_groups = map.contains_key(serde_yaml::Value::String("proxy-groups".into()));
    if !has_proxies && !has_groups {
        return Err("内容缺少 proxies/proxy-groups 字段（已保留旧配置）".into());
    }

    // 统一覆盖为本地可控端口与随机 secret，保证前端 API 与系统代理地址始终一致
    map.insert(
        serde_yaml::Value::String("mode".into()),
        serde_yaml::Value::String("rule".into()),
    );
    apply_local_overrides(map, secret);

    let normalized = serde_yaml::to_string(&doc)
        .map_err(|e| format!("序列化 YAML 失败: {e}"))?;

    let tmp_path = target.with_extension("yaml.tmp");
    fs::write(&tmp_path, normalized).map_err(|e| format!("写入临时文件失败: {e}"))?;

    if target.exists() {
        let _ = fs::copy(target, target.with_extension("yaml.bak"));
    }
    fs::rename(&tmp_path, target).map_err(|e| format!("替换配置失败: {e}"))?;
    Ok(())
}

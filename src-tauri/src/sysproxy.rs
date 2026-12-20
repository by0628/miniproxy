use std::io;
use windows_sys::Win32::Networking::WinInet::{
    InternetSetOptionW, INTERNET_OPTION_REFRESH, INTERNET_OPTION_SETTINGS_CHANGED,
};
use winreg::enums::{HKEY_CURRENT_USER, KEY_READ, KEY_WRITE};
use winreg::RegKey;

const INTERNET_SETTINGS: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Internet Settings";

#[derive(Clone, Debug)]
pub struct ProxyBackup {
    pub enable: u32,
    pub server: String,
    pub overrides: String,
}

fn open_internet_settings(write: bool) -> io::Result<RegKey> {
    let flags = if write { KEY_READ | KEY_WRITE } else { KEY_READ };
    RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(INTERNET_SETTINGS, flags)
}

fn notify_wininet_changed() {
    unsafe {
        InternetSetOptionW(
            std::ptr::null_mut(),
            INTERNET_OPTION_SETTINGS_CHANGED,
            std::ptr::null(),
            0,
        );
        InternetSetOptionW(
            std::ptr::null_mut(),
            INTERNET_OPTION_REFRESH,
            std::ptr::null(),
            0,
        );
    }
}

pub fn backup_current() -> io::Result<ProxyBackup> {
    let key = open_internet_settings(false)?;
    Ok(ProxyBackup {
        enable: key.get_value("ProxyEnable").unwrap_or(0),
        server: key.get_value("ProxyServer").unwrap_or_default(),
        overrides: key.get_value("ProxyOverride").unwrap_or_default(),
    })
}

pub fn set_system_proxy(host_port: &str) -> io::Result<()> {
    let key = open_internet_settings(true)?;
    key.set_value("ProxyEnable", &1u32)?;
    key.set_value("ProxyServer", &host_port)?;
    key.set_value(
        "ProxyOverride",
        &"localhost;127.*;10.*;172.16.*;192.168.*;<local>",
    )?;
    notify_wininet_changed();
    Ok(())
}

pub fn restore_system_proxy(backup: Option<&ProxyBackup>) {
    // 没有快照说明我们从未接管过系统代理，什么都不做，
    // 绝不能把用户原有的代理（例如 FlClash 的）关掉。
    let Some(b) = backup else {
        return;
    };
    if let Ok(key) = open_internet_settings(true) {
        let _ = key.set_value("ProxyEnable", &b.enable);
        let _ = key.set_value("ProxyServer", &b.server);
        let _ = key.set_value("ProxyOverride", &b.overrides);
        notify_wininet_changed();
    }
}

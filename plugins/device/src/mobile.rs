use std::path::Path;

use serde::Deserialize;
use serde::de::DeserializeOwned;
use tauri::plugin::{PluginApi, PluginHandle};
use tauri::{AppHandle, Runtime};

use crate::{AlarmAccess, DbKey, Error, KeyStorage, Result, from_hex, to_hex};

pub fn init<R: Runtime, C: DeserializeOwned>(_app: &AppHandle<R>, api: PluginApi<R, C>) -> crate::Result<Device<R>> {
    #[cfg(target_os = "android")]
    let handle = api.register_android_plugin("dev.sachiva.device", "DevicePlugin")?;
    #[cfg(target_os = "ios")]
    compile_error!("sachiva-device has no iOS implementation");
    Ok(Device(handle))
}

pub struct Device<R: Runtime>(PluginHandle<R>);

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct KeyReply {
    key: Option<String>,
    created: bool,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct KeyArgs {
    may_create: bool,
    key: Option<String>,
}

impl<R: Runtime> Device<R> {
    /// See the desktop version: a key is only made when `may_create` is true.
    pub fn db_key(&self, _dir: &Path, may_create: bool) -> Result<DbKey> {
        let r: KeyReply = self.0.run_mobile_plugin("dbKey", KeyArgs { may_create, key: None })?;
        let key = from_hex(&r.key.ok_or(Error::KeyMissing)?).ok_or(Error::KeyDamaged)?;
        Ok(DbKey { key, created: r.created, storage: KeyStorage::AndroidKeystore })
    }

    pub fn set_db_key(&self, _dir: &Path, key: &[u8; 32]) -> Result<KeyStorage> {
        self.0
            .run_mobile_plugin::<serde_json::Value>("setDbKey", KeyArgs { may_create: true, key: Some(to_hex(key)) })?;
        Ok(KeyStorage::AndroidKeystore)
    }

    /// Android has no keyring here: the app keeps sync secrets encrypted
    /// with the database key, which the Android Keystore protects.
    pub fn secret(&self, _name: &str) -> Result<Option<String>> {
        Err(Error::NoKeyring)
    }

    pub fn set_secret(&self, _name: &str, _value: &str) -> Result<()> {
        Err(Error::NoKeyring)
    }

    pub fn clear_secret(&self, _name: &str) -> Result<()> {
        Err(Error::NoKeyring)
    }

    pub fn alarm_access(&self) -> Result<AlarmAccess> {
        Ok(self.0.run_mobile_plugin("alarmAccess", ())?)
    }

    /// Opens the system page; check `alarm_access` again when the app resumes.
    pub fn open_alarm_settings(&self) -> Result<()> {
        self.0.run_mobile_plugin::<serde_json::Value>("openAlarmSettings", ())?;
        Ok(())
    }

    pub fn open_battery_settings(&self) -> Result<()> {
        self.0.run_mobile_plugin::<serde_json::Value>("openBatterySettings", ())?;
        Ok(())
    }

    /// Opens the Tailscale app. False when it is not installed.
    pub fn open_tailscale(&self) -> Result<bool> {
        #[derive(Deserialize)]
        struct Reply {
            opened: bool,
        }
        Ok(self.0.run_mobile_plugin::<Reply>("openTailscale", ())?.opened)
    }

    /// GET a page from Sachiva's GitHub releases (Kotlin refuses any other address).
    pub fn fetch_text(&self, url: &str) -> Result<String> {
        #[derive(Deserialize)]
        struct Reply {
            text: String,
        }
        let r: Reply = self.0.run_mobile_plugin("fetchText", serde_json::json!({ "url": url }))?;
        Ok(r.text)
    }

    /// Download an APK, check it against the release's SHA256SUMS.txt, and open
    /// Android's installer on it.
    pub fn install_apk(&self, apk_url: &str, sums_url: &str, name: &str) -> Result<()> {
        self.0.run_mobile_plugin::<serde_json::Value>(
            "installApk",
            serde_json::json!({ "apkUrl": apk_url, "sumsUrl": sums_url, "name": name }),
        )?;
        Ok(())
    }
}

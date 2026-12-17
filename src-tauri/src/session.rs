use std::{collections::HashMap, fs, io::Write, path::Path, sync::Mutex};
use tauri::{AppHandle, Manager, State, Webview};
use aes_gcm::{Aes256Gcm, KeyInit, Nonce, aead::{Aead, OsRng}};
use argon2::Argon2;
use rand::RngCore;
use serde::{Deserialize, Serialize};

const BACKUP_MAGIC: &[u8; 8] = b"FFLYBKP1";
#[derive(Serialize, Deserialize)]
struct BackupEnvelope { version: u8, salt: String, nonce: String, ciphertext: String }

fn b64(data: &[u8]) -> String { use base64::Engine; base64::engine::general_purpose::STANDARD.encode(data) }
fn unb64(data: &str) -> Result<Vec<u8>, String> { use base64::Engine; base64::engine::general_purpose::STANDARD.decode(data).map_err(|_| "Invalid backup encoding".into()) }

#[tauri::command]
pub async fn export_backup(app: AppHandle, webview: Webview, password: String, path: String) -> Result<(), String> {
    main_only(&webview)?;
    if password.len() < 8 { return Err("Use a backup password with at least 8 characters".into()); }
    let data = read_session(&app.path().app_data_dir().map_err(|e| e.to_string())?.join("tab-session.json"))?;
    if data.is_null() { return Err("There is no saved session to export".into()); }
    let mut salt = [0u8; 16]; let mut nonce = [0u8; 12]; OsRng.fill_bytes(&mut salt); OsRng.fill_bytes(&mut nonce);
    let mut key = [0u8; 32]; Argon2::default().hash_password_into(password.as_bytes(), &salt, &mut key).map_err(|_| "Could not derive backup key".to_string())?;
    let cipher = Aes256Gcm::new_from_slice(&key).map_err(|_| "Could not initialize encryption".to_string())?;
    let encrypted = cipher.encrypt(Nonce::from_slice(&nonce), serde_json::to_vec(&data).map_err(|e| e.to_string())?.as_ref()).map_err(|_| "Could not encrypt backup".to_string())?;
    key.fill(0);
    let mut bytes = BACKUP_MAGIC.to_vec(); bytes.extend(serde_json::to_vec(&BackupEnvelope { version: 1, salt: b64(&salt), nonce: b64(&nonce), ciphertext: b64(&encrypted) }).map_err(|e| e.to_string())?);
    fs::write(path, bytes).map_err(|e| format!("Could not write backup: {e}"))
}

#[tauri::command]
pub async fn inspect_backup(webview: Webview, path: String, password: String) -> Result<serde_json::Value, String> {
    main_only(&webview)?;
    let bytes = fs::read(path).map_err(|e| format!("Could not read backup: {e}"))?;
    if bytes.len() < 8 || &bytes[..8] != BACKUP_MAGIC { return Err("This is not a supported FireFly backup".into()); }
    let env: BackupEnvelope = serde_json::from_slice(&bytes[8..]).map_err(|_| "Backup is malformed".to_string())?;
    if env.version != 1 { return Err("This backup version is not supported".into()); }
    let salt = unb64(&env.salt)?; let nonce = unb64(&env.nonce)?; let cipherbytes = unb64(&env.ciphertext)?;
    if salt.len()!=16 || nonce.len()!=12 { return Err("Backup is malformed".into()); }
    let mut key=[0u8;32]; Argon2::default().hash_password_into(password.as_bytes(), &salt, &mut key).map_err(|_| "Could not derive backup key".to_string())?;
    let cipher=Aes256Gcm::new_from_slice(&key).map_err(|_| "Could not initialize decryption".to_string())?;
    let plaintext=cipher.decrypt(Nonce::from_slice(&nonce), cipherbytes.as_ref()).map_err(|_| "Incorrect password or damaged backup".to_string())?; key.fill(0);
    let session: serde_json::Value=serde_json::from_slice(&plaintext).map_err(|_| "Backup contents are invalid".to_string())?;
    if !session.get("tabs").and_then(|v|v.as_array()).is_some() || !session.get("version").and_then(|v|v.as_u64()).is_some() { return Err("Backup contents are incompatible".into()); }
    Ok(session)
}

#[derive(Default)]
pub struct SessionStorage(pub Mutex<()>);

fn main_only(webview: &Webview) -> Result<(), String> {
    if webview.label() == "main" {
        Ok(())
    } else {
        Err("Tab session commands are only available to the main UI".into())
    }
}

fn read_session(path: &Path) -> Result<serde_json::Value, String> {
    match fs::read(path) {
        Ok(bytes) => Ok(serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(serde_json::Value::Null),
        Err(error) => Err(error.to_string()),
    }
}

fn write_session(path: &Path, session: &serde_json::Value) -> Result<(), String> {
    let temporary = path.with_extension("tmp");
    let bytes = serde_json::to_vec(session).map_err(|error| error.to_string())?;
    let mut file = fs::File::create(&temporary).map_err(|error| error.to_string())?;
    file.write_all(&bytes).map_err(|error| error.to_string())?;
    file.sync_all().map_err(|error| error.to_string())?;
    drop(file);
    // Replace only after a complete write, preserving the previous session on failure.
    fs::rename(temporary, path).map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn load_tab_session(
    app: AppHandle,
    webview: Webview,
    storage: State<'_, SessionStorage>,
) -> Result<serde_json::Value, String> {
    main_only(&webview)?;
    let _guard = storage.0.lock().map_err(|error| error.to_string())?;
    let path = app
        .path()
        .app_data_dir()
        .map_err(|error| error.to_string())?;
    read_session(&path.join("tab-session.json"))
}

#[tauri::command]
pub async fn save_tab_session(
    app: AppHandle,
    webview: Webview,
    storage: State<'_, SessionStorage>,
    session: serde_json::Value,
) -> Result<(), String> {
    main_only(&webview)?;
    let _guard = storage.0.lock().map_err(|error| error.to_string())?;
    let directory = app
        .path()
        .app_data_dir()
        .map_err(|error| error.to_string())?;
    fs::create_dir_all(&directory).map_err(|error| error.to_string())?;
    write_session(&directory.join("tab-session.json"), &session)
}

#[tauri::command]
pub async fn get_tab_urls(
    app: AppHandle,
    webview: Webview,
) -> Result<HashMap<String, String>, String> {
    main_only(&webview)?;
    Ok(app
        .webviews()
        .into_iter()
        .filter_map(|(label, view)| {
            let id = label.strip_prefix("tab_")?;
            let mut url = view.url().ok()?;
            if !matches!(url.scheme(), "http" | "https") {
                return None;
            }
            let _ = url.set_username("");
            let _ = url.set_password(None);
            Some((id.to_owned(), url.to_string()))
        })
        .collect())
}

pub fn persist_live_urls(app: &AppHandle) -> Result<(), String> {
    // Read native views before acquiring the storage lock: webview queries may marshal
    // to the UI thread, which could itself be waiting on a pending session write.
    let urls: HashMap<String, String> = app
        .webviews()
        .into_iter()
        .filter_map(|(label, view)| {
            let id = label.strip_prefix("tab_")?;
            let mut url = view.url().ok()?;
            let _ = url.set_username("");
            let _ = url.set_password(None);
            matches!(url.scheme(), "http" | "https").then(|| (id.to_owned(), url.to_string()))
        })
        .collect();
    let storage = app.state::<SessionStorage>();
    let _guard = storage.0.lock().map_err(|error| error.to_string())?;
    let path = app
        .path()
        .app_data_dir()
        .map_err(|error| error.to_string())?
        .join("tab-session.json");
    let mut session = read_session(&path)?;
    if let Some(tabs) = session
        .get_mut("tabs")
        .and_then(|value| value.as_array_mut())
    {
        for tab in tabs {
            if let Some(url) = tab
                .get("id")
                .and_then(|id| id.as_str())
                .and_then(|id| urls.get(id))
            {
                tab["url"] = serde_json::Value::String(url.clone());
            }
        }
        write_session(&path, &session)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_file_survives_replacement_and_handles_missing_or_corrupt_data() {
        let directory =
            std::env::temp_dir().join(format!("firefly-session-test-{}", std::process::id()));
        fs::create_dir_all(&directory).unwrap();
        let path = directory.join("tab-session.json");
        assert!(read_session(&path).unwrap().is_null());
        let first = serde_json::json!({ "version": 1, "tabs": [], "activeTabId": null });
        write_session(&path, &first).unwrap();
        assert_eq!(read_session(&path).unwrap(), first);
        let next = serde_json::json!({ "version": 1, "tabs": [{ "id": "a", "url": "https://example.com/" }], "activeTabId": "a" });
        write_session(&path, &next).unwrap();
        assert_eq!(read_session(&path).unwrap(), next);
        fs::write(&path, b"{broken").unwrap();
        assert!(read_session(&path).unwrap().is_null());
        fs::remove_file(path).unwrap();
        fs::remove_dir(directory).unwrap();
    }
}

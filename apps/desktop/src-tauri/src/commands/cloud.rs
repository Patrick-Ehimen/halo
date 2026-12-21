use tauri::AppHandle;

use crate::cloud::{self, CloudStatus};
use crate::error::IpcError;

/// Whether sync is available here and who's signed in.
#[tauri::command]
#[specta::specta]
pub fn cloud_status(app: AppHandle) -> CloudStatus {
    cloud::status(&app)
}

/// Emails a sign-in code.
#[tauri::command]
#[specta::specta]
pub async fn cloud_send_code(app: AppHandle, email: String) -> Result<(), IpcError> {
    Ok(cloud::send_code(&app, &email).await?)
}

/// Signs in with the emailed code.
#[tauri::command]
#[specta::specta]
pub async fn cloud_verify(
    app: AppHandle,
    email: String,
    code: String,
) -> Result<CloudStatus, IpcError> {
    Ok(cloud::verify(&app, &email, &code).await?)
}

/// Syncs now instead of waiting for the next round.
#[tauri::command]
#[specta::specta]
pub fn cloud_sync_now(app: AppHandle) {
    cloud::sync::kick(&app);
}

/// Signs out on this Mac. Local data stays.
#[tauri::command]
#[specta::specta]
pub async fn cloud_sign_out(app: AppHandle) -> Result<CloudStatus, IpcError> {
    Ok(cloud::sign_out(&app).await?)
}

/// Whether Google Calendar can be connected here, and how it's doing.
#[tauri::command]
#[specta::specta]
pub fn calendar_status(app: AppHandle) -> cloud::google::CalendarStatus {
    cloud::google::status(&app)
}

/// Connects Google Calendar in the browser, then imports events.
#[tauri::command]
#[specta::specta]
pub async fn calendar_connect(app: AppHandle) -> Result<cloud::google::CalendarStatus, IpcError> {
    Ok(cloud::google::connect(&app).await?)
}

/// Imports events now instead of waiting.
#[tauri::command]
#[specta::specta]
pub fn calendar_refresh(app: AppHandle) {
    cloud::google::refresh(&app);
}

/// Disconnects Google Calendar and removes its events from the timeline.
#[tauri::command]
#[specta::specta]
pub async fn calendar_disconnect(
    app: AppHandle,
) -> Result<cloud::google::CalendarStatus, IpcError> {
    Ok(cloud::google::disconnect(&app).await?)
}

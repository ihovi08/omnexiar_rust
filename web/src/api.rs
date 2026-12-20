//! Calls to omnexiar-server. Same origin, so the session cookie goes along by itself.
use gloo_net::http::{Request, Response};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::Value;

/// Signed out: the page is already on its way to the sign-in screen.
pub const SIGNED_OUT: &str = "__signed_out__";

/// An error the server explained: `title`/`detail` drive the sign-in alert, `error` is the plain message.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct ApiErr {
    pub error: String,
    pub title: Option<String>,
    pub detail: Option<String>,
    #[serde(default)]
    pub locked: bool,
    /// The two-factor step ended (ticket expired or too many wrong codes): start again from the password.
    #[serde(default)]
    pub restart: bool,
    /// The HTTP status (404 shows the not-found page).
    #[serde(skip)]
    pub status: u16,
}
impl ApiErr {
    fn msg(m: &str) -> Self { Self { error: m.into(), ..Default::default() } }
    pub fn signed_out(&self) -> bool { self.error == SIGNED_OUT }
}

async fn read<T: DeserializeOwned>(r: Response, redirect_on_401: bool) -> Result<T, ApiErr> {
    let status = r.status();
    let v: Value = r.json().await.unwrap_or(Value::Null);
    if status == 401 && redirect_on_401 {
        let loc = leptos::prelude::window().location();
        let _ = loc.set_href("/login");
        return Err(ApiErr::msg(SIGNED_OUT));
    }
    if !(200..300).contains(&status) {
        let mut e: ApiErr = serde_json::from_value(v).unwrap_or_default();
        if e.error.is_empty() {
            e.error = "Something went wrong. Please try again.".into();
        }
        e.status = status;
        return Err(e);
    }
    serde_json::from_value(v).map_err(|e| ApiErr::msg(&format!("Unexpected answer from the server ({e})")))
}

pub async fn get<T: DeserializeOwned>(path: &str) -> Result<T, ApiErr> {
    let r = Request::get(path).send().await.map_err(|_| ApiErr::msg("Can't reach the server"))?;
    read(r, true).await
}

pub async fn post<T: DeserializeOwned, B: Serialize>(path: &str, body: &B) -> Result<T, ApiErr> {
    let req = Request::post(path).json(body).map_err(|e| ApiErr::msg(&e.to_string()))?;
    let r = req.send().await.map_err(|_| ApiErr::msg("Can't reach the server"))?;
    read(r, !path.starts_with("/api/auth/login")).await
}

/// A file as the raw request body (not multipart), so the server can cap the size while reading it.
pub async fn post_file<T: DeserializeOwned>(path: &str, file: &web_sys::File, name_header: &str) -> Result<T, ApiErr> {
    let req = Request::post(path)
        .header("Content-Type", "application/octet-stream")
        .header("x-file-name", name_header)
        .body(wasm_bindgen::JsValue::from(file.clone()))
        .map_err(|e| ApiErr::msg(&e.to_string()))?;
    let r = req.send().await.map_err(|_| ApiErr::msg("Upload failed. Check your connection and try again."))?;
    read(r, true).await
}

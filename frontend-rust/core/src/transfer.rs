//! Keep the ticket exchange open until both HTTP and the tunnel complete.
use super::*;
use web_sys::{Request, RequestInit, Response};

async fn transfer(token: &str, body: Option<&JsValue>) -> Result<Response> {
    let options = RequestInit::new();
    if let Some(body) = body {
        options.set_method("PUT");
        options.set_body(body);
    }
    let request = Request::new_with_str_and_init("/transfer", &options)?;
    request
        .headers()
        .set("Authorization", &format!("Bearer {token}"))?;
    let window = web_sys::window().unwrap();
    let response: Response = JsFuture::from(window.fetch_with_request(&request))
        .await?
        .dyn_into()?;
    if !response.ok() {
        return Err(bad(&format!(
            "Asset transfer failed (HTTP {})",
            response.status()
        )));
    }
    Ok(response)
}

pub async fn upload(c: &Client, input: JsValue) -> Result<JsValue> {
    use msg::UploadAsset as Step;
    let blob: web_sys::Blob = input.dyn_into()?;
    let mut exchange = c.upload_asset(blob.size() as u64).map_err(failure)?;
    loop {
        match exchange.next().await.map_err(failure)? {
            Step::Ready(ticket) => {
                transfer(&ticket.token, Some(&blob)).await?;
            }
            Step::Stored(stored) => return Ok(stored.js()),
            Step::Refused(e) => return Err(failure(e.into())),
            _ => unreachable!(),
        }
    }
}

pub async fn download(c: &Client, pin: datamodel::entities::core::AssetRef) -> Result<JsValue> {
    use msg::DownloadAsset as Step;
    let mut exchange = c.download_asset(pin).map_err(failure)?;
    let ticket = match exchange.next().await.map_err(failure)? {
        Step::Ready(t) => t,
        Step::Failed(e) => return Err(failure(e.into())),
        _ => unreachable!(),
    };
    let response = transfer(&ticket.token, None).await?;
    let data = JsFuture::from(response.array_buffer()?).await?;
    let bytes = js_sys::Uint8Array::new(&data);
    if u64::from(bytes.length()) != ticket.size_bytes {
        return Err(bad("Incomplete asset transfer"));
    }
    match exchange.next().await.map_err(failure)? {
        Step::Finished(_) => Ok(bytes.into()),
        Step::Failed(e) => Err(failure(e.into())),
        _ => unreachable!(),
    }
}

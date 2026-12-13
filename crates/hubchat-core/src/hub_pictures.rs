use super::*;
use crate::pictures::{PictureRecord, MAX_WIRE_BYTES};

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn picture_http()-> &'static reqwest::Client {
    static CLIENT: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
    CLIENT.get_or_init(||crate::tls::http().redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(5)).timeout(Duration::from_secs(10)).build().expect("picture HTTP"))
}
/// A browser's client takes no settings: each request carries the limit (`PICTURE_WHOLE`), and
/// `picture_redirected` refuses what the native client never follows.
#[cfg(target_arch = "wasm32")]
pub(crate) fn picture_http()-> &'static reqwest::Client {
    static CLIENT: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
    CLIENT.get_or_init(reqwest::Client::new)
}
/// The whole request's time limit (natively the client's own, the same).
pub(crate) const PICTURE_WHOLE: Duration = Duration::from_secs(10);
/// The answer came from somewhere else than the address asked: a browser follows a
/// redirect by itself, and a picture is taken only from the hub that was asked.
#[cfg(target_arch = "wasm32")]
pub(crate) fn picture_redirected(response:&reqwest::Response, asked:&str)->bool {
    !Url::parse(asked).is_ok_and(|a|a.origin()==response.url().origin() && a.path()==response.url().path())
}
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn picture_redirected(_response:&reqwest::Response, _asked:&str)->bool { false }
pub(crate) fn picture_refused()->Error { Error::Hub{status:502,detail:"Picture request failed".into()} }
pub(crate) async fn read_picture_wire(response:reqwest::Response, err_label:&str)->Result<Vec<u8>> {
    let status=response.status();
    // Never read an unbounded error body or include image bytes in diagnostics.
    if !status.is_success() {
        if status.as_u16() == 403 {
            let mut body = Vec::new();
            let mut stream = response.bytes_stream();
            while let Some(Ok(chunk)) = stream.next().await {
                let take = chunk.len().min(4096usize.saturating_sub(body.len()));
                body.extend_from_slice(&chunk[..take]);
                if body.len() >= 4096 { break; }
            }
            if let Ok(text) = String::from_utf8(body) {
                let err = crate::hub::parse_hub_error(403, text);
                if err.is_hub_token() { return Err(err); }
            }
        }
        return Err(Error::Hub{status:status.as_u16(),detail:err_label.into()});
    }
    if response.content_length().is_some_and(|n|n>MAX_WIRE_BYTES as u64) { return Err(Error::Invalid("Picture response exceeds limit".into())); }
    let mut body=Vec::new();let mut stream=response.bytes_stream();
    while let Some(chunk)=stream.next().await {
        let chunk=chunk?;
        if body.len()+chunk.len()>MAX_WIRE_BYTES { return Err(Error::Invalid("Picture response exceeds limit".into())); }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}
async fn picture_answer(response:reqwest::Response, peer:bool)->Result<Option<PictureRecord>> {
    let body=read_picture_wire(response,"Profile picture request failed").await?;
    #[derive(Deserialize)] struct Answer { picture: Option<PictureRecord>, #[serde(default)] picture_owner:Option<String> }
    let mut answer:Answer=serde_json::from_slice(&body).map_err(|_|Error::Invalid("Invalid picture response".into()))?;
    if peer && !answer.picture_owner.as_deref().is_some_and(crate::pictures::valid_owner) { return Err(Error::Invalid("Missing picture identity".into())); }
    if let Some(p)=&mut answer.picture { p.meta.picture_owner=if peer {answer.picture_owner} else {None}; }
    if let Some(p)=&answer.picture { p.decoded()?; }
    Ok(answer.picture)
}
impl HubClient {
    pub async fn picture(&self, me:&Identity, peer:&str)->Result<Option<PictureRecord>> {
        self.session_work(async {
        let asked=self.addr.join("/api/profile-picture");
        let response=self.apply_hub_token(picture_http().get(&asked).query(&[("slug",peer)])
            .header("X-Org-Auth",me.auth_header()).timeout(PICTURE_WHOLE)).send().await?;
        if picture_redirected(&response,&asked) { return Err(picture_refused()); }
        picture_answer(response,peer!=me.address()).await
        }).await
    }
    pub async fn set_picture(&self, me:&Identity, record:&PictureRecord)->Result<PictureRecord> {
        self.session_work(async {
        record.decoded()?;
        let asked=self.addr.join("/api/profile-picture");
        let response=self.apply_hub_token(picture_http().post(&asked).header("X-Org-Auth",me.auth_header())
            .json(&serde_json::json!({"slug":me.address(),"picture":record})).timeout(PICTURE_WHOLE)).send().await?;
        if picture_redirected(&response,&asked) { return Err(picture_refused()); }
        picture_answer(response,false).await?.ok_or_else(||Error::Invalid("Missing picture acknowledgement".into()))
        }).await
    }
}

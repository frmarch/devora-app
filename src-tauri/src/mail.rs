//! Mailpit client: reads captured emails through its REST API (done from Rust to avoid WebView CORS).
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
#[serde(rename_all(deserialize = "PascalCase", serialize = "snake_case"))]
pub struct MailAddress {
    #[serde(default, deserialize_with = "null_default")]
    pub name: String,
    #[serde(default, deserialize_with = "null_default")]
    pub address: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all(deserialize = "PascalCase", serialize = "snake_case"))]
pub struct MailSummary {
    #[serde(rename(deserialize = "ID"))]
    pub id: String,
    #[serde(default)]
    pub read: bool,
    #[serde(default)]
    pub from: Option<MailAddress>,
    #[serde(default, deserialize_with = "null_default")]
    pub to: Vec<MailAddress>,
    #[serde(default, deserialize_with = "null_default")]
    pub subject: String,
    #[serde(default, deserialize_with = "null_default")]
    pub created: String,
    #[serde(default, deserialize_with = "null_default")]
    pub snippet: String,
    #[serde(default)]
    pub attachments: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct MailList {
    #[serde(default)]
    pub total: u32,
    #[serde(default)]
    pub unread: u32,
    #[serde(default, deserialize_with = "null_default")]
    pub messages: Vec<MailSummary>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all(deserialize = "PascalCase", serialize = "snake_case"))]
pub struct MailAttachment {
    #[serde(default, rename(deserialize = "FileName"), deserialize_with = "null_default")]
    pub name: String,
    #[serde(default, deserialize_with = "null_default")]
    pub content_type: String,
    #[serde(default)]
    pub size: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct MailHeader { pub name: String, pub value: String }

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all(deserialize = "PascalCase", serialize = "snake_case"))]
pub struct MailDetail {
    #[serde(rename(deserialize = "ID"))]
    pub id: String,
    #[serde(default)]
    pub from: Option<MailAddress>,
    #[serde(default, deserialize_with = "null_default")]
    pub to: Vec<MailAddress>,
    #[serde(default, deserialize_with = "null_default")]
    pub cc: Vec<MailAddress>,
    #[serde(default, deserialize_with = "null_default")]
    pub subject: String,
    #[serde(default, deserialize_with = "null_default")]
    pub date: String,
    #[serde(default, rename(deserialize = "HTML"), deserialize_with = "null_default")]
    pub html: String,
    #[serde(default, deserialize_with = "null_default")]
    pub text: String,
    #[serde(default, deserialize_with = "null_default")]
    pub attachments: Vec<MailAttachment>,
    /// Filled from the separate headers endpoint.
    #[serde(skip_deserializing)]
    pub headers: Vec<MailHeader>,
}

/// Mailpit sends `null` for empty lists and missing strings; treat it as the default.
fn null_default<'de, D, T>(d: D) -> Result<T, D::Error>
where D: serde::Deserializer<'de>, T: Deserialize<'de> + Default {
    Ok(Option::<T>::deserialize(d)?.unwrap_or_default())
}

pub fn parse_list(json: &str) -> Result<MailList, String> {
    serde_json::from_str(json).map_err(|e| format!("Respuesta de Mailpit inválida: {e}"))
}

/// `headers` is Mailpit's `{ "Name": ["value", ...] }` object; one entry per value.
pub fn parse_detail(json: &str, headers: &str) -> Result<MailDetail, String> {
    let mut d: MailDetail = serde_json::from_str(json).map_err(|e| format!("Respuesta de Mailpit inválida: {e}"))?;
    let map: std::collections::BTreeMap<String, Vec<String>> = serde_json::from_str(headers).unwrap_or_default();
    d.headers = map.into_iter()
        .flat_map(|(name, values)| values.into_iter().map(move |value| MailHeader { name: name.clone(), value }))
        .collect();
    Ok(d)
}

fn client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder().timeout(std::time::Duration::from_secs(5)).build().map_err(|e| e.to_string())
}

async fn send(req: reqwest::RequestBuilder) -> Result<String, String> {
    let r = req.send().await.map_err(|_| "Mailpit no responde. Inícialo desde Inicio.".to_string())?;
    if !r.status().is_success() {
        return Err(format!("Mailpit respondió {}", r.status()));
    }
    r.text().await.map_err(|e| e.to_string())
}

fn api(ui_port: u16, path: &str) -> String { format!("http://127.0.0.1:{ui_port}/api/v1/{path}") }

pub async fn list(ui_port: u16) -> Result<MailList, String> {
    parse_list(&send(client()?.get(api(ui_port, "messages?limit=200"))).await?)
}

/// Opening a message in Mailpit also marks it as read.
pub async fn get(ui_port: u16, id: &str) -> Result<MailDetail, String> {
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        return Err("Identificador de correo inválido".into());
    }
    let c = client()?;
    let body = send(c.get(api(ui_port, &format!("message/{id}")))).await?;
    let headers = send(c.get(api(ui_port, &format!("message/{id}/headers")))).await.unwrap_or_default();
    parse_detail(&body, &headers)
}

pub async fn delete_all(ui_port: u16) -> Result<(), String> {
    send(client()?.delete(api(ui_port, "messages"))).await.map(|_| ())
}

/// Unread count for the tray tooltip; `None` when Mailpit does not answer.
pub async fn unread(ui_port: u16) -> Option<u32> {
    let body = send(client().ok()?.get(api(ui_port, "messages?limit=1")).timeout(std::time::Duration::from_secs(1))).await.ok()?;
    parse_list(&body).ok().map(|l| l.unread)
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST: &str = r#"{"total":2,"unread":1,"count":2,"messages_count":2,"messages_unread":1,"start":0,"tags":[],"messages":[
{"ID":"6ZbJmKjB5Cw9Qy2xRtNpVa","MessageID":"20240105.abc@example.test","Read":false,"From":{"Name":"Devora Test","Address":"devora@localhost"},"To":[{"Name":"","Address":"ana@example.com"},{"Name":"Luis","Address":"luis@example.com"}],"Cc":[],"Bcc":[],"ReplyTo":[],"Subject":"Pedido #1042","Created":"2024-01-05T10:15:30.123456789Z","Tags":[],"Size":2048,"Attachments":1,"Snippet":"Gracias por tu compra"},
{"ID":"Hq3fWnLm8TzXc4YdPe9Rba","MessageID":"x@y","Read":true,"From":null,"To":null,"Cc":null,"Bcc":null,"ReplyTo":null,"Subject":"","Created":"2024-01-04T08:00:00Z","Tags":["wp"],"Size":512,"Attachments":0,"Snippet":""}]}"#;

    const DETAIL: &str = r#"{"ID":"6ZbJmKjB5Cw9Qy2xRtNpVa","MessageID":"m@x","From":{"Name":"Devora Test","Address":"devora@localhost"},"To":[{"Name":"","Address":"ana@example.com"}],"Cc":[{"Name":"","Address":"cc@example.com"}],"Bcc":[],"ReplyTo":[],"ReturnPath":"devora@localhost","Subject":"Pedido #1042","ListUnsubscribe":{"Header":"","Links":[],"Errors":"","HeaderPost":""},"Date":"2024-01-05T10:15:30Z","Tags":[],"Text":"Hola","HTML":"<p>Hola</p>","Size":2048,"Inline":[],"Attachments":[{"PartID":"2","FileName":"factura.pdf","ContentType":"application/pdf","ContentID":"","Size":1234}]}"#;

    #[test]
    fn list_parses_summaries_and_unread() {
        let l = parse_list(LIST).unwrap();
        assert_eq!((l.total, l.unread, l.messages.len()), (2, 1, 2));
        let m = &l.messages[0];
        assert_eq!((m.id.as_str(), m.read, m.subject.as_str(), m.attachments), ("6ZbJmKjB5Cw9Qy2xRtNpVa", false, "Pedido #1042", 1));
        assert_eq!(m.from.as_ref().unwrap().address, "devora@localhost");
        assert_eq!(m.to.iter().map(|a| a.address.as_str()).collect::<Vec<_>>(), ["ana@example.com", "luis@example.com"]);
        assert_eq!(m.created, "2024-01-05T10:15:30.123456789Z");
        assert_eq!(m.snippet, "Gracias por tu compra");
    }

    #[test]
    fn list_tolerates_null_fields() {
        let m = &parse_list(LIST).unwrap().messages[1];
        assert!(m.read && m.from.is_none() && m.to.is_empty());
    }

    #[test]
    fn detail_parses_bodies_and_attachments() {
        let d = parse_detail(DETAIL, "{\"Subject\":[\"Pedido #1042\"],\"Received\":[\"a\",\"b\"]}").unwrap();
        assert_eq!((d.html.as_str(), d.text.as_str(), d.cc.len()), ("<p>Hola</p>", "Hola", 1));
        assert_eq!((d.attachments[0].name.as_str(), d.attachments[0].content_type.as_str(), d.attachments[0].size), ("factura.pdf", "application/pdf", 1234));
        let h: Vec<(&str, &str)> = d.headers.iter().map(|h| (h.name.as_str(), h.value.as_str())).collect();
        assert_eq!(h, [("Received", "a"), ("Received", "b"), ("Subject", "Pedido #1042")]);
    }

    #[test]
    fn serializes_snake_case_for_the_ui() {
        let v = serde_json::to_value(parse_list(LIST).unwrap()).unwrap();
        assert_eq!(v["messages"][0]["id"], "6ZbJmKjB5Cw9Qy2xRtNpVa");
        assert_eq!(v["messages"][0]["from"]["address"], "devora@localhost");
    }

    #[test]
    fn unread_gives_up_quickly_when_mailpit_hangs() {
        // Accepts connections but never answers: the tray poll must not wait for the 5 s client timeout.
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let start = std::time::Instant::now();
        assert_eq!(tauri::async_runtime::block_on(unread(port)), None);
        assert!(start.elapsed() < std::time::Duration::from_secs(2), "took {:?}", start.elapsed());
        drop(l);
    }
}

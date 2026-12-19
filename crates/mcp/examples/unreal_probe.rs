//! Discovery only. Never forwards a Studio token or executes an editor tool.
use reqwest::{
    Client, Response,
    header::{ACCEPT, CONTENT_TYPE, HeaderMap},
};
use serde_json::{Value, json};
use std::time::Duration;
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn decode(bytes: &[u8], sse: bool, id: u64) -> Result<Option<Value>> {
    let frames = if sse {
        let text = String::from_utf8_lossy(bytes).replace("\r\n", "\n");
        text.split_terminator("\n\n")
            .take(text.matches("\n\n").count())
            .map(|event| {
                event
                    .lines()
                    .filter_map(|line| line.strip_prefix("data:"))
                    .collect::<Vec<_>>()
                    .join("\n")
            })
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
    } else {
        vec![std::str::from_utf8(bytes)?.to_owned()]
    };
    for frame in frames {
        let msg: Value = serde_json::from_str(&frame)?;
        if msg["jsonrpc"] == "2.0" && msg["id"] == id {
            if let Some(result) = msg.get("result") {
                return Ok(Some(result.clone()));
            }
            return Err("MCP request rejected".into());
        }
    }
    Ok(None)
}

async fn reply(mut response: Response, id: u64) -> Result<Value> {
    let sse = response
        .headers()
        .get(CONTENT_TYPE)
        .is_some_and(|s| s.as_bytes().starts_with(b"text/event-stream"));
    let mut data = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        if data.len() + chunk.len() > 8 * 1024 * 1024 {
            return Err("MCP response exceeded 8 MiB".into());
        }
        data.extend_from_slice(&chunk);
        if sse && let Some(result) = decode(&data, true, id)? {
            return Ok(result);
        }
    }
    decode(&data, sse, id)?.ok_or_else(|| "No matching MCP response".into())
}

async fn discover(port: u16) -> Result<Value> {
    let url = format!("http://127.0.0.1:{port}/mcp");
    let client = Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(8))
        .build()?;
    let mut headers = HeaderMap::new();
    headers.insert(ACCEPT, "application/json, text/event-stream".parse()?);
    let init = client
        .post(&url)
        .headers(headers.clone())
        .json(&json!({
            "jsonrpc":"2.0","id":1,"method":"initialize","params":{
                "protocolVersion":"2025-11-25","capabilities":{},
                "clientInfo":{"name":"makria-discovery","version":env!("CARGO_PKG_VERSION")}
            }
        }))
        .send()
        .await?
        .error_for_status()?;
    if let Some(session) = init.headers().get("mcp-session-id") {
        headers.insert("mcp-session-id", session.clone());
    }
    let info = reply(init, 1).await?;
    let version = info["protocolVersion"]
        .as_str()
        .ok_or("Missing MCP protocol version")?;
    if !matches!(version, "2025-11-25" | "2025-06-18" | "2025-03-26") {
        return Err("Unsupported MCP version".into());
    }
    headers.insert("mcp-protocol-version", version.parse()?);
    client
        .post(&url)
        .headers(headers.clone())
        .json(&json!({
            "jsonrpc":"2.0","method":"notifications/initialized"
        }))
        .send()
        .await?
        .error_for_status()?;
    let listing = client
        .post(&url)
        .headers(headers)
        .json(&json!({
            "jsonrpc":"2.0","method":"tools/list","params":{},"id":2
        }))
        .send()
        .await?
        .error_for_status()?;
    let result = reply(listing, 2).await?;
    let names = result["tools"]
        .as_array()
        .ok_or("Missing MCP tool list")?
        .iter()
        .filter_map(|t| t["name"].as_str())
        .collect::<Vec<_>>();
    Ok(
        json!({"server":info["serverInfo"]["name"],"version":version,"tools":names,"more":!result["nextCursor"].is_null()}),
    )
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    let port = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "8000".into())
        .parse()?;
    println!("{}", discover(port).await?);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn handles_fragmented_events_and_notifications() {
        let mut bytes=b": keepalive\r\n\r\ndata: {\"jsonrpc\":\"2.0\",\"method\":\"notice\"}\n\ndata: {\"jsonrpc\":\"2.0\",\"id\":2,\"result\":{}}".to_vec();
        assert!(decode(&bytes, true, 2).unwrap().is_none());
        bytes.extend(b"\r\n\r\n");
        assert_eq!(decode(&bytes, true, 2).unwrap(), Some(json!({})));
        assert!(decode(&bytes, true, 1).unwrap().is_none());
    }
    #[test]
    fn rejects_rpc_error() {
        assert!(decode(br#"{"jsonrpc":"2.0","id":1,"error":{"code":-1}}"#, false, 1).is_err());
    }
}

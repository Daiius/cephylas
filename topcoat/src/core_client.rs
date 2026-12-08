//! core の API を叩く小さな HTTP クライアント。
//!
//! 相手は同じ compose のネットワークにいる core だけなので、平文の HTTP/1.1 で
//! `GET` を 1 本送り、`Connection: close` で応答の終わりまで読む。core は応答に
//! `Content-Length` を付け、接続を閉じる（prd/02-core.md §REST API（現行））。
//! HTTP クライアントの crate は足さない（prd/06-web-topcoat.md）。
//!
//! - 1 本につき 5 秒の期限を付ける。接続・送信・応答の読み込みのすべてを含む。
//! - 2xx 以外のステータス、読めない応答、期限切れは、どれも失敗にする。
//! - 失敗の文言は固定で、URL を含まない。

use std::time::Duration;

use serde::de::DeserializeOwned;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
    time::timeout,
};

/// 1 本の取得の期限（prd/06-web-topcoat.md §データ取得）。
pub const FETCH_TIMEOUT: Duration = Duration::from_secs(5);

/// 応答の大きさの上限。24 時間分を間引いた応答は数百 KB に収まる。
const MAX_RESPONSE_BYTES: u64 = 16 * 1024 * 1024;

/// `API_URL` の既定値。compose の core のサービス名（prd/06-web-topcoat.md §データ取得）。
pub const DEFAULT_API_URL: &str = "http://cephylas:7878";

/// 取得の失敗。文言は固定（URL や内部の情報を含めない）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FetchError {
    Connect,
    Timeout,
    Status(u16),
    InvalidResponse,
    InvalidBody,
}

impl std::fmt::Display for FetchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FetchError::Connect => write!(f, "could not connect to core"),
            FetchError::Timeout => write!(f, "core did not respond in time"),
            FetchError::Status(code) => write!(f, "core responded with {code}"),
            FetchError::InvalidResponse => write!(f, "core returned a malformed response"),
            FetchError::InvalidBody => write!(f, "core returned an unexpected body"),
        }
    }
}

/// core の場所。`http://host[:port][/prefix]` の形だけを受け付ける。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoreClient {
    host: String,
    port: u16,
    /// パスの前に付ける部分（末尾の `/` は除く）。無ければ空。
    prefix: String,
    timeout: Duration,
}

impl CoreClient {
    /// `API_URL` の値を読む。`https` や形の違う値は、起動の時点で失敗にする。
    pub fn parse(url: &str) -> Result<Self, String> {
        let rest = url.strip_prefix("http://").ok_or_else(|| {
            "API_URL は http:// で始まる URL にする（https は扱わない）".to_string()
        })?;
        let (authority, prefix) = match rest.find('/') {
            Some(i) => (&rest[..i], rest[i..].trim_end_matches('/')),
            None => (rest, ""),
        };
        let (host, port) = match authority.rsplit_once(':') {
            Some((host, port)) => (
                host,
                port.parse::<u16>()
                    .map_err(|_| "API_URL のポートが読めない".to_string())?,
            ),
            None => (authority, 80),
        };
        if host.is_empty() {
            return Err("API_URL にホスト名が無い".to_string());
        }
        Ok(CoreClient {
            host: host.to_string(),
            port,
            prefix: prefix.to_string(),
            timeout: FETCH_TIMEOUT,
        })
    }

    #[cfg(test)]
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// `path` を GET し、本文を JSON として `T` に読む。
    pub async fn get_json<T: DeserializeOwned>(&self, path: &str) -> Result<T, FetchError> {
        let body = self.get(path).await?;
        serde_json::from_slice(&body).map_err(|_| FetchError::InvalidBody)
    }

    /// `path` を GET し、2xx の応答の本文を返す。
    pub async fn get(&self, path: &str) -> Result<Vec<u8>, FetchError> {
        match timeout(self.timeout, self.get_inner(path)).await {
            Ok(result) => result,
            Err(_) => Err(FetchError::Timeout),
        }
    }

    async fn get_inner(&self, path: &str) -> Result<Vec<u8>, FetchError> {
        let mut stream = TcpStream::connect((self.host.as_str(), self.port))
            .await
            .map_err(|_| FetchError::Connect)?;
        let host_header = if self.port == 80 {
            self.host.clone()
        } else {
            format!("{}:{}", self.host, self.port)
        };
        let request = format!(
            "GET {}{} HTTP/1.1\r\nHost: {}\r\nAccept: application/json\r\nConnection: close\r\n\r\n",
            self.prefix, path, host_header
        );
        stream
            .write_all(request.as_bytes())
            .await
            .map_err(|_| FetchError::Connect)?;

        let mut raw = Vec::new();
        (&mut stream)
            .take(MAX_RESPONSE_BYTES + 1)
            .read_to_end(&mut raw)
            .await
            .map_err(|_| FetchError::InvalidResponse)?;
        if raw.len() as u64 > MAX_RESPONSE_BYTES {
            return Err(FetchError::InvalidResponse);
        }
        parse_response(raw)
    }
}

/// 応答の全体（ヘッダと本文）から、2xx の本文を取り出す。
fn parse_response(raw: Vec<u8>) -> Result<Vec<u8>, FetchError> {
    let head_end = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or(FetchError::InvalidResponse)?;
    let head = std::str::from_utf8(&raw[..head_end]).map_err(|_| FetchError::InvalidResponse)?;
    let mut lines = head.split("\r\n");

    let status_line = lines.next().ok_or(FetchError::InvalidResponse)?;
    let mut parts = status_line.splitn(3, ' ');
    let version = parts.next().unwrap_or_default();
    if !version.starts_with("HTTP/1.") {
        return Err(FetchError::InvalidResponse);
    }
    let status: u16 = parts
        .next()
        .and_then(|code| code.parse().ok())
        .ok_or(FetchError::InvalidResponse)?;

    let mut content_length: Option<usize> = None;
    for line in lines {
        let Some((name, value)) = line.split_once(':') else {
            return Err(FetchError::InvalidResponse);
        };
        let value = value.trim();
        if name.eq_ignore_ascii_case("content-length") {
            content_length = Some(value.parse().map_err(|_| FetchError::InvalidResponse)?);
        } else if name.eq_ignore_ascii_case("transfer-encoding") {
            // core は chunked を使わない。来たら読めない応答として扱う。
            return Err(FetchError::InvalidResponse);
        }
    }

    if !(200..300).contains(&status) {
        return Err(FetchError::Status(status));
    }

    let mut body = raw;
    body.drain(..head_end + 4);
    match content_length {
        Some(len) if body.len() < len => Err(FetchError::InvalidResponse),
        Some(len) => {
            body.truncate(len);
            Ok(body)
        }
        None => Ok(body),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::TcpListener;

    #[test]
    fn parses_api_url() {
        let c = CoreClient::parse("http://cephylas:7878").unwrap();
        assert_eq!(
            (c.host.as_str(), c.port, c.prefix.as_str()),
            ("cephylas", 7878, "")
        );
        let c = CoreClient::parse("http://example.test/cephylas/").unwrap();
        assert_eq!(
            (c.host.as_str(), c.port, c.prefix.as_str()),
            ("example.test", 80, "/cephylas")
        );
        assert!(CoreClient::parse("https://example.test").is_err());
        assert!(CoreClient::parse("http://:7878").is_err());
        assert!(CoreClient::parse("http://host:port").is_err());
    }

    #[test]
    fn parses_a_response() {
        let ok = b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}".to_vec();
        assert_eq!(parse_response(ok).unwrap(), b"{}");
        let not_found = b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n".to_vec();
        assert_eq!(parse_response(not_found), Err(FetchError::Status(404)));
        let redirect = b"HTTP/1.1 302 Found\r\nLocation: /x\r\n\r\n".to_vec();
        assert_eq!(parse_response(redirect), Err(FetchError::Status(302)));
        let short = b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\n{}".to_vec();
        assert_eq!(parse_response(short), Err(FetchError::InvalidResponse));
        let chunked =
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2\r\n{}\r\n0\r\n\r\n".to_vec();
        assert_eq!(parse_response(chunked), Err(FetchError::InvalidResponse));
        assert_eq!(
            parse_response(b"garbage".to_vec()),
            Err(FetchError::InvalidResponse)
        );
    }

    /// 1 回だけ接続を受け、決まった応答を返す偽の core。応答が None なら、読むだけで何も返さない。
    async fn fake_core(
        response: Option<&'static str>,
    ) -> (CoreClient, tokio::task::JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut buf = vec![0u8; 1024];
            let n = socket.read(&mut buf).await.unwrap();
            let request = String::from_utf8_lossy(&buf[..n]).into_owned();
            match response {
                Some(r) => socket.write_all(r.as_bytes()).await.unwrap(),
                None => tokio::time::sleep(Duration::from_secs(5)).await,
            }
            request
        });
        let client = CoreClient::parse(&format!("http://{addr}/base")).unwrap();
        (client, handle)
    }

    #[tokio::test]
    async fn gets_json_from_core() {
        let (client, server) = fake_core(Some(
            "HTTP/1.1 200 OK\r\nContent-Length: 30\r\nConnection: close\r\n\r\n{\"percentage\":{\"t\":[],\"v\":[]}}",
        ))
        .await;
        let cpu: crate::usages::HostCpu = client.get_json("/host/usages/cpu").await.unwrap();
        assert!(cpu.percentage.t.is_empty());
        let request = server.await.unwrap();
        assert!(
            request.starts_with("GET /base/host/usages/cpu HTTP/1.1\r\n"),
            "{request}"
        );
        assert!(request.contains("\r\nConnection: close\r\n"));
    }

    #[tokio::test]
    async fn times_out() {
        let (client, _server) = fake_core(None).await;
        let client = client.with_timeout(Duration::from_millis(100));
        assert_eq!(client.get("/usages/cpu").await, Err(FetchError::Timeout));
    }

    #[tokio::test]
    async fn invalid_body_is_an_error() {
        let (client, _server) =
            fake_core(Some("HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n[]")).await;
        let result: Result<crate::usages::HostCpu, _> = client.get_json("/host/usages/cpu").await;
        assert_eq!(result.unwrap_err(), FetchError::InvalidBody);
    }

    #[tokio::test]
    async fn connection_refused_is_an_error() {
        // bind して閉じたポートは、すぐには再利用されない
        let port = TcpListener::bind("127.0.0.1:0")
            .await
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let client = CoreClient::parse(&format!("http://127.0.0.1:{port}")).unwrap();
        assert_eq!(client.get("/usages/cpu").await, Err(FetchError::Connect));
    }
}

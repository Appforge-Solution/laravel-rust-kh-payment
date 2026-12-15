//! A small in-process HTTP/1.1 mock gateway on `tokio::net::TcpListener`,
//! plus ephemeral RSA-2048 test keys (never real merchant keys).
//!
//! Routes match on method and path (query ignored). Responses queued for a
//! route are served in order and the last one repeats. Every request is
//! recorded for assertions.

#![allow(dead_code)]

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};

use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

#[derive(Clone, Debug)]
pub struct MockResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl MockResponse {
    pub fn json(status: u16, body: &Value) -> Self {
        Self {
            status,
            headers: vec![("Content-Type".into(), "application/json".into())],
            body: serde_json::to_vec(body).unwrap(),
        }
    }

    pub fn ok_json(body: Value) -> Self {
        Self::json(200, &body)
    }

    pub fn bytes(status: u16, content_type: &str, body: impl Into<Vec<u8>>) -> Self {
        Self {
            status,
            headers: vec![("Content-Type".into(), content_type.into())],
            body: body.into(),
        }
    }

    pub fn xml(body: &str) -> Self {
        Self::bytes(200, "application/xml", body.as_bytes())
    }

    pub fn status(status: u16) -> Self {
        Self::bytes(status, "text/plain", format!("status {status}"))
    }
}

#[derive(Clone, Debug)]
pub struct Recorded {
    pub method: String,
    pub path: String,
    pub query: String,
    pub headers: HashMap<String, String>,
    pub body: Vec<u8>,
}

impl Recorded {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(&name.to_ascii_lowercase()).map(String::as_str)
    }

    pub fn json(&self) -> Value {
        serde_json::from_slice(&self.body).expect("the request body is JSON")
    }

    pub fn text(&self) -> String {
        String::from_utf8(self.body.clone()).expect("the request body is UTF-8")
    }
}

type Routes = HashMap<(String, String), VecDeque<MockResponse>>;

#[derive(Clone)]
pub struct MockServer {
    base: String,
    routes: Arc<Mutex<Routes>>,
    requests: Arc<Mutex<Vec<Recorded>>>,
}

impl MockServer {
    pub async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let server = Self {
            base,
            routes: Arc::default(),
            requests: Arc::default(),
        };
        let handle = server.clone();
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let handle = handle.clone();
                tokio::spawn(async move { handle.serve(stream).await });
            }
        });
        server
    }

    pub fn url(&self) -> &str {
        &self.base
    }

    /// Queues a response for `method path`.
    pub fn on(&self, method: &str, path: &str, response: MockResponse) -> &Self {
        self.routes
            .lock()
            .unwrap()
            .entry((method.to_owned(), path.to_owned()))
            .or_default()
            .push_back(response);
        self
    }

    pub fn requests(&self) -> Vec<Recorded> {
        self.requests.lock().unwrap().clone()
    }

    pub fn requests_to(&self, path: &str) -> Vec<Recorded> {
        self.requests()
            .into_iter()
            .filter(|request| request.path == path)
            .collect()
    }

    fn respond(&self, method: &str, path: &str) -> MockResponse {
        let mut routes = self.routes.lock().unwrap();
        match routes.get_mut(&(method.to_owned(), path.to_owned())) {
            Some(queue) if queue.len() > 1 => queue.pop_front().unwrap(),
            Some(queue) if !queue.is_empty() => queue[0].clone(),
            _ => {
                // Routes ending in "/" also match signed GET paths below them.
                let prefix = routes
                    .keys()
                    .filter(|(m, p)| m == method && p.ends_with('/') && path.starts_with(p.as_str()))
                    .max_by_key(|(_, p)| p.len())
                    .cloned();
                match prefix.and_then(|key| routes.get_mut(&key)) {
                    Some(queue) if queue.len() > 1 => queue.pop_front().unwrap(),
                    Some(queue) if !queue.is_empty() => queue[0].clone(),
                    _ => MockResponse::bytes(404, "text/plain", format!("no route for {method} {path}")),
                }
            }
        }
    }

    async fn serve(&self, mut stream: TcpStream) {
        let mut buffer = Vec::new();
        let mut chunk = [0_u8; 8192];
        let header_end = loop {
            if let Some(end) = find(&buffer, b"\r\n\r\n") {
                break end;
            }
            match stream.read(&mut chunk).await {
                Ok(0) | Err(_) => return,
                Ok(read) => buffer.extend_from_slice(&chunk[..read]),
            }
        };
        let head = String::from_utf8_lossy(&buffer[..header_end]).into_owned();
        let mut lines = head.split("\r\n");
        let mut request_line = lines.next().unwrap_or_default().split(' ');
        let method = request_line.next().unwrap_or_default().to_owned();
        let target = request_line.next().unwrap_or_default().to_owned();
        let headers: HashMap<String, String> = lines
            .filter_map(|line| line.split_once(':'))
            .map(|(name, value)| (name.trim().to_ascii_lowercase(), value.trim().to_owned()))
            .collect();
        let length: usize = headers
            .get("content-length")
            .and_then(|value| value.parse().ok())
            .unwrap_or(0);
        let mut body = buffer[header_end + 4..].to_vec();
        while body.len() < length {
            match stream.read(&mut chunk).await {
                Ok(0) | Err(_) => break,
                Ok(read) => body.extend_from_slice(&chunk[..read]),
            }
        }
        let (path, query) = match target.split_once('?') {
            Some((path, query)) => (path.to_owned(), query.to_owned()),
            None => (target.clone(), String::new()),
        };
        self.requests.lock().unwrap().push(Recorded {
            method: method.clone(),
            path: path.clone(),
            query,
            headers,
            body,
        });

        let response = self.respond(&method, &path);
        let mut head = format!(
            "HTTP/1.1 {} Mock\r\nContent-Length: {}\r\nConnection: close\r\n",
            response.status,
            response.body.len()
        );
        for (name, value) in &response.headers {
            head.push_str(&format!("{name}: {value}\r\n"));
        }
        head.push_str("\r\n");
        let _ = stream.write_all(head.as_bytes()).await;
        let _ = stream.write_all(&response.body).await;
        let _ = stream.shutdown().await;
    }
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|window| window == needle)
}

// ---------------------------------------------------------------- test keys

use std::sync::OnceLock;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use rsa::pkcs1::EncodeRsaPrivateKey;
use rsa::pkcs8::{EncodePrivateKey, EncodePublicKey};
use rsa::sha2::Sha256;
use rsa::{PrivateKey, PublicKey};

pub struct Keys {
    pub merchant: PrivateKey,
    pub gateway: PrivateKey,
    pub attacker: PrivateKey,
}

pub fn keys() -> &'static Keys {
    static KEYS: OnceLock<Keys> = OnceLock::new();
    KEYS.get_or_init(|| {
        let generate = || PrivateKey::new(&mut getrandom::SysRng, 2048).expect("test key");
        Keys {
            merchant: generate(),
            gateway: generate(),
            attacker: generate(),
        }
    })
}

fn pem(label: &str, der: &[u8]) -> String {
    let body = STANDARD.encode(der);
    let lines: Vec<&str> = body
        .as_bytes()
        .chunks(64)
        .map(|c| std::str::from_utf8(c).unwrap())
        .collect();
    format!("-----BEGIN {label}-----\n{}\n-----END {label}-----\n", lines.join("\n"))
}

pub fn private_pem(key: &PrivateKey) -> String {
    pem("RSA PRIVATE KEY", key.to_pkcs1_der().unwrap().as_bytes())
}

pub fn pkcs8_pem(key: &PrivateKey) -> String {
    pem("PRIVATE KEY", key.to_pkcs8_der().unwrap().as_bytes())
}

pub fn public_pem(key: &PrivateKey) -> String {
    pem(
        "PUBLIC KEY",
        key.to_public_key().to_public_key_der().unwrap().as_bytes(),
    )
}

pub fn sign(key: &PrivateKey, text: &str) -> String {
    STANDARD.encode(key.pkcs1v15_sign::<Sha256>(text.as_bytes()).unwrap())
}

pub fn verify(key: &PublicKey, text: &str, signature: &str) -> bool {
    STANDARD
        .decode(signature)
        .is_ok_and(|raw| key.pkcs1v15_verify::<Sha256>(text.as_bytes(), &raw).is_ok())
}

pub fn merchant_signed(text: &str, signature: &str) -> bool {
    verify(&keys().merchant.to_public_key(), text, signature)
}

/// A gateway JSON answer signed over the values in order.
pub fn signed_answer(key: &PrivateKey, fields: &[(&str, Value)]) -> MockResponse {
    let mut map = serde_json::Map::new();
    let mut values = Vec::new();
    for (name, value) in fields {
        values.push(match value {
            Value::String(s) => s.clone(),
            other => other.to_string(),
        });
        map.insert((*name).to_owned(), value.clone());
    }
    map.insert("signature".into(), Value::String(sign(key, &values.join("|"))));
    MockResponse::ok_json(Value::Object(map))
}

pub fn gateway_answer(fields: &[(&str, Value)]) -> MockResponse {
    signed_answer(&keys().gateway, fields)
}

/// Percent-decodes one path segment.
pub fn unescape(segment: &str) -> String {
    let bytes = segment.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            out.push(u8::from_str_radix(&segment[i + 1..i + 3], 16).unwrap());
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).unwrap()
}

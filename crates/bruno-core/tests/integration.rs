//! 端到端执行引擎测试：本地 TCP mock server + 真实 reqwest 请求。
//! 覆盖脚本、digest、oauth2、awsv4、multipart/file 请求体。

use bruno_core::runner::SendRequestInput;
use bruno_core::execute_request;
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone)]
struct Recorded {
    method: String,
    path: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Recorded {
    fn header(&self, name: &str) -> String {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.clone())
            .unwrap_or_default()
    }
}

struct MockServer {
    port: u16,
    seen: Arc<Mutex<Vec<Recorded>>>,
}

fn read_request(stream: &mut TcpStream) -> Option<Recorded> {
    stream.set_read_timeout(Some(std::time::Duration::from_secs(5))).ok()?;
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        let n = stream.read(&mut chunk).ok()?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(pos) = find_headers_end(&buf) {
            let head = String::from_utf8_lossy(&buf[..pos]).to_string();
            let mut lines = head.split("\r\n");
            let request_line = lines.next().unwrap_or("");
            let mut parts = request_line.split(' ');
            let method = parts.next().unwrap_or("").to_string();
            let path = parts.next().unwrap_or("").to_string();
            let headers: Vec<(String, String)> = lines
                .filter_map(|l| l.split_once(':'))
                .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
                .collect();
            let content_length = headers
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case("content-length"))
                .and_then(|(_, v)| v.parse::<usize>().ok())
                .unwrap_or(0);
            let body_start = pos + 4;
            while buf.len() < body_start + content_length {
                let n = stream.read(&mut chunk).ok()?;
                if n == 0 {
                    break;
                }
                buf.extend_from_slice(&chunk[..n]);
            }
            let body = buf[body_start..std::cmp::min(buf.len(), body_start + content_length)].to_vec();
            return Some(Recorded { method, path, headers, body });
        }
    }
    None
}

fn find_headers_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n")
}

impl MockServer {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().unwrap().port();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let seen_clone = seen.clone();
        let counter = Arc::new(AtomicUsize::new(0));
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let Some(req) = read_request(&mut stream) else { continue };
                let index = counter.fetch_add(1, Ordering::SeqCst);
                seen_clone.lock().unwrap().push(req.clone());

                let (status, extra_headers, body) = if req.path.starts_with("/token") {
                    (
                        "200 OK",
                        vec![("Content-Type", "application/json")],
                        r#"{"access_token":"tok123","token_type":"Bearer","expires_in":3600}"#.to_string(),
                    )
                } else if req.path.starts_with("/ntlm") {
                    // 三段握手：无凭据 → 裸 NTLM；Type1 → Type2；Type3 → 200
                    let auth = req.header("authorization");
                    if !auth.starts_with("NTLM ") {
                        (
                            "401 Unauthorized",
                            vec![("WWW-Authenticate", "NTLM")],
                            r#"{"error":"auth required"}"#.into(),
                        )
                    } else {
                        let raw = base64_decode(auth.trim_start_matches("NTLM ").trim());
                        let msg_type = raw
                            .as_ref()
                            .filter(|r| r.len() >= 12)
                            .map(|r| u32::from_le_bytes([r[8], r[9], r[10], r[11]]))
                            .unwrap_or(0);
                        if msg_type == 1 {
                            // 分支里其它 header 都是 &'static str，这里同样借成静态
                            let challenge: &'static str = Box::leak(ntlm_type2().into_boxed_str());
                            (
                                "401 Unauthorized",
                                vec![("WWW-Authenticate", challenge)],
                                r#"{"error":"need type3"}"#.into(),
                            )
                        } else {
                            let echo = json!({
                                "ok": true,
                                "authorization": auth,
                                "payload": base64_decode(auth.trim_start_matches("NTLM ").trim())
                                    .map(|r| r.len())
                                    .unwrap_or(0),
                            });
                            ("200 OK", vec![("Content-Type", "application/json")], echo.to_string())
                        }
                    }
                } else if req.path.starts_with("/digest") {
                    if req.header("authorization").starts_with("Digest ") {
                        ("200 OK", vec![("Content-Type", "application/json")], r#"{"ok":true}"#.into())
                    } else {
                        (
                            "401 Unauthorized",
                            vec![(
                                "WWW-Authenticate",
                                r#"Digest realm="bruno", qop="auth", nonce="n0nce", opaque="op""#,
                            )],
                            r#"{"error":"auth required"}"#.into(),
                        )
                    }
                } else {
                    // 回显：收到的 header 与 body 长度，便于断言
                    let body_text = String::from_utf8_lossy(&req.body).to_string();
                    let echo = json!({
                        "ok": true,
                        "index": index,
                        "method": req.method,
                        "contentType": req.header("content-type"),
                        "authorization": req.header("authorization"),
                        "bodyLength": req.body.len(),
                        "body": body_text,
                    });
                    ("200 OK", vec![("Content-Type", "application/json")], echo.to_string())
                };

                let mut response = format!(
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n",
                    body.len()
                );
                for (k, v) in extra_headers {
                    response.push_str(&format!("{k}: {v}\r\n"));
                }
                response.push_str("\r\n");
                response.push_str(&body);
                let _ = stream.write_all(response.as_bytes());
                let _ = stream.flush();
            }
        });
        Self { port, seen }
    }

    fn url(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}{}", self.port, path)
    }

    fn requests(&self) -> Vec<Recorded> {
        self.seen.lock().unwrap().clone()
    }
}

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("bruno-rs-it-{name}"));
    let _ = std::fs::create_dir_all(&dir);
    dir
}

fn input(item: Value, base: &str) -> SendRequestInput {
    SendRequestInput {
        item,
        collection: json!({ "pathname": base.replace('\\', "/") }),
        environment: None,
        variables: None,
        options: None,
    }
}

#[tokio::test]
async fn script_mutates_request_and_tests_report() {
    let server = MockServer::start();
    let item = json!({
        "name": "scripted",
        "type": "http-request",
        "request": {
            "method": "GET",
            "url": server.url("/echo"),
            "headers": [],
            "body": { "mode": "none" },
            "script": { "req": "req.setHeader('x-from-script', 'yes'); bru.setVar('tag', 'v1');" },
            "tests": "test('status 200', function(){ expect(res.getStatus()).to.equal(200); }); test('echo tag', function(){ expect(res.getBody().body).to.include(''); });"
        }
    });
    let response = execute_request(input(item, &temp_dir("script").to_string_lossy())).await.unwrap();
    assert_eq!(response.status, 200);
    assert!(server.requests()[0].header("x-from-script") == "yes");
    assert_eq!(response.test_results.len(), 2);
    assert!(response.test_results.iter().all(|t| t.status == "pass"), "{:?}", response.test_results);
    assert_eq!(response.runtime_variables.get("tag").map(String::as_str), Some("v1"));
}

#[tokio::test]
async fn postman_pm_scripts_affect_request_and_tests() {
    let server = MockServer::start();
    let item = json!({
        "name": "pm-scripted",
        "type": "http-request",
        "request": {
            "method": "GET",
            "url": format!("{}/{{{{path}}}}", server.url("")),
            "headers": [],
            "body": { "mode": "none" },
            "script": { "req": "pm.environment.set('path', 'pmpath'); pm.set('tag', 'pm1');" },
            "tests": "pm.test('status 200', function(){ pm.expect(pm.response.code).to.equal(200); }); pm.test('env var', function(){ pm.expect(pm.environment.get('path')).to.equal('pmpath'); });"
        }
    });
    let response = execute_request(input(item, &temp_dir("pm-script").to_string_lossy())).await.unwrap();
    assert_eq!(response.status, 200);
    assert_eq!(server.requests()[0].path, "/pmpath");
    assert_eq!(response.runtime_variables.get("path").map(String::as_str), Some("pmpath"));
    assert_eq!(response.runtime_variables.get("tag").map(String::as_str), Some("pm1"));
    assert_eq!(response.test_results.len(), 2);
    assert!(response.test_results.iter().all(|t| t.status == "pass"), "{:?}", response.test_results);
}

#[tokio::test]
async fn imported_postman_query_is_sent_only_once() {
    let server = MockServer::start();
    let raw = format!("{}/orders?limit=10&page=2", server.url(""));
    let collection = json!({
        "info": { "name": "Imported", "schema": "https://schema.getpostman.com/json/collection/v2.1.0/collection.json" },
        "item": [{
            "name": "List Orders",
            "request": {
                "method": "GET",
                "url": {
                    "raw": raw,
                    "query": [
                        { "key": "limit", "value": "10" },
                        { "key": "page", "value": "2" }
                    ]
                }
            }
        }]
    });
    let converted = bruno_core::postman_to_bruno(&collection).expect("convert");
    let item = converted["collection"]["items"][0].clone();

    let response = execute_request(input(item, &temp_dir("import-query").to_string_lossy()))
        .await
        .expect("send");
    assert_eq!(response.status, 200);
    let path = &server.requests()[0].path;
    assert_eq!(path, "/orders?limit=10&page=2", "query 不应重复追加：{path}");
}

#[tokio::test]
async fn digest_auth_retries_with_challenge() {
    let server = MockServer::start();
    let item = json!({
        "name": "digest",
        "type": "http-request",
        "request": {
            "method": "GET",
            "url": server.url("/digest"),
            "headers": [],
            "body": { "mode": "none" },
            "auth": { "mode": "digest", "digest": { "username": "alice", "password": "secret" } }
        }
    });
    let response = execute_request(input(item, &temp_dir("digest").to_string_lossy())).await.unwrap();
    assert_eq!(response.status, 200, "第二次请求应通过 digest 认证");
    let requests = server.requests();
    assert_eq!(requests.len(), 2, "应发生 401 后重试");
    let auth = requests[1].header("authorization");
    assert!(auth.starts_with("Digest "), "{auth}");
    assert!(auth.contains("username=\"alice\""), "{auth}");
    assert!(auth.contains("qop=auth"), "{auth}");
    assert!(auth.contains("uri=\"/digest\""), "{auth}");
}

#[tokio::test]
async fn inherited_auth_from_collection_is_sent() {
    // 复现：「认证方式选继承」时界面显示集合里的 Bearer，但请求不带 Authorization → 401。
    let server = MockServer::start();
    let item = json!({
        "uid": "req-1",
        "name": "inherited",
        "type": "http-request",
        "request": {
            "method": "GET",
            "url": server.url("/echo"),
            "headers": [],
            "body": { "mode": "none" },
            "auth": { "mode": "inherit" }
        }
    });
    let collection = json!({
        "pathname": temp_dir("inherit").to_string_lossy(),
        "root": { "request": { "auth": {
            "mode": "bearer", "bearer": { "token": "{{token}}" }
        } } },
        // 文件夹自身也是 inherit，必须继续上溯到集合根
        "items": [
            { "uid": "f1", "type": "folder",
              "root": { "request": { "auth": { "mode": "inherit" } } },
              "items": [ { "uid": "req-1", "type": "http-request" } ] }
        ]
    });
    let response = execute_request(SendRequestInput {
        item,
        collection,
        environment: None,
        variables: Some(json!({ "token": "abc123" })),
        options: None,
    })
    .await
    .unwrap();

    assert_eq!(response.status, 200);
    assert_eq!(server.requests()[0].header("authorization"), "Bearer abc123");
    // 响应概览 / Timeline / 底部网络面板都读 requestSent.headers，必须能列出这个头
    let sent = response.request_sent["headers"].as_array().cloned().unwrap_or_default();
    assert!(
        sent.iter().any(|h| h["name"] == "authorization" && h["value"] == "Bearer abc123"),
        "requestSent.headers 缺少 Authorization：{sent:?}"
    );
}

#[tokio::test]
async fn draft_only_auth_edits_are_sent() {
    // 复现：界面里把认证方式切成 Bearer 并填了 token（还在 draft，未保存），
    // 发送后服务端却收不到 Authorization。
    let server = MockServer::start();
    let item = json!({
        "uid": "req-draft",
        "name": "draft-bearer",
        "type": "http-request",
        "request": {
            "method": "GET",
            "url": server.url("/echo"),
            "headers": [],
            "body": { "mode": "none" },
            "auth": { "mode": "none" }
        },
        "draft": {
            "request": {
                "method": "GET",
                "url": server.url("/echo"),
                "headers": [],
                "body": { "mode": "none" },
                "auth": { "mode": "bearer", "bearer": { "token": "{{token}}" } }
            }
        }
    });
    let response = execute_request(SendRequestInput {
        item,
        collection: json!({ "pathname": temp_dir("draft").to_string_lossy() }),
        environment: None,
        variables: Some(json!({ "token": "draft123" })),
        options: None,
    })
    .await
    .unwrap();

    assert_eq!(response.status, 200);
    assert_eq!(server.requests()[0].header("authorization"), "Bearer draft123");
    let sent = response.request_sent["headers"].as_array().cloned().unwrap_or_default();
    assert!(
        sent.iter().any(|h| h["name"] == "authorization" && h["value"] == "Bearer draft123"),
        "requestSent.headers 缺少 Authorization：{sent:?}"
    );
}

#[tokio::test]
async fn oauth2_client_credentials_attaches_bearer() {
    let server = MockServer::start();
    let item = json!({
        "name": "oauth",
        "type": "http-request",
        "request": {
            "method": "GET",
            "url": server.url("/echo"),
            "headers": [],
            "body": { "mode": "none" },
            "auth": { "mode": "oauth2", "oauth2": {
                "grantType": "client_credentials",
                "accessTokenUrl": server.url("/token"),
                "clientId": "cid",
                "clientSecret": "csecret",
                "tokenPlacement": "header"
            }}
        }
    });
    let response = execute_request(input(item, &temp_dir("oauth").to_string_lossy())).await.unwrap();
    assert_eq!(response.status, 200);
    let requests = server.requests();
    assert_eq!(requests[0].path, "/token");
    assert_eq!(requests[1].header("authorization"), "Bearer tok123");
}

#[tokio::test]
async fn awsv4_signs_request() {
    let server = MockServer::start();
    let item = json!({
        "name": "aws",
        "type": "http-request",
        "request": {
            "method": "GET",
            "url": server.url("/echo"),
            "headers": [],
            "body": { "mode": "none" },
            "auth": { "mode": "awsv4", "awsv4": {
                "accessKeyId": "AKIDEXAMPLE",
                "secretAccessKey": "SECRET",
                "service": "s3",
                "region": "us-east-1"
            }}
        }
    });
    let response = execute_request(input(item, &temp_dir("aws").to_string_lossy())).await.unwrap();
    assert_eq!(response.status, 200);
    let auth = server.requests()[0].header("authorization");
    assert!(auth.starts_with("AWS4-HMAC-SHA256 Credential=AKIDEXAMPLE/"), "{auth}");
    assert!(auth.contains("SignedHeaders="), "{auth}");
    assert!(server.requests()[0].header("x-amz-date").ends_with('Z'));
}

#[tokio::test]
async fn multipart_and_file_bodies_are_sent() {
    let dir = temp_dir("multipart");
    let upload = dir.join("upload.txt");
    std::fs::write(&upload, b"hello-upload").unwrap();
    let server = MockServer::start();

    let item = json!({
        "name": "upload",
        "type": "http-request",
        "request": {
            "method": "POST",
            "url": server.url("/echo"),
            "headers": [],
            "body": { "mode": "multipartForm", "multipartForm": [
                { "name": "field", "type": "text", "value": "v1", "enabled": true },
                { "name": "file", "type": "file", "value": [upload.to_string_lossy()], "enabled": true }
            ]}
        }
    });
    let response = execute_request(input(item, &dir.to_string_lossy())).await.unwrap();
    assert_eq!(response.status, 200);
    let requests = server.requests();
    let content_type = requests[0].header("content-type");
    assert!(content_type.starts_with("multipart/form-data; boundary="), "{content_type}");
    let body = String::from_utf8_lossy(&requests[0].body).to_string();
    assert!(body.contains("name=\"field\"") && body.contains("v1"), "{body}");
    assert!(body.contains("hello-upload"), "{body}");

    // file / binary body：相对路径基于集合目录解析
    let item = json!({
        "name": "binary",
        "type": "http-request",
        "request": {
            "method": "POST",
            "url": server.url("/echo"),
            "headers": [],
            "body": { "mode": "file", "file": [
                { "filePath": "upload.txt", "contentType": "text/plain", "selected": true }
            ]}
        }
    });
    let response = execute_request(input(item, &dir.to_string_lossy())).await.unwrap();
    assert_eq!(response.status, 200);
    let last = server.requests().last().cloned().unwrap();
    assert_eq!(last.header("content-type"), "text/plain");
    assert_eq!(String::from_utf8_lossy(&last.body), "hello-upload");
}

// ---------------------------------------------------------------- NTLM / OAuth1 / EdgeGrid

fn base64_decode(input: &str) -> Option<Vec<u8>> {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.decode(input).ok()
}

/// 固定 server challenge 的 Type2，供 NTLM 握手测试使用。
fn ntlm_type2() -> String {
    use base64::Engine;
    let mut msg = Vec::new();
    msg.extend_from_slice(b"NTLMSSP\0");
    msg.extend_from_slice(&2u32.to_le_bytes());
    msg.extend_from_slice(&[0u8; 8]); // TargetNameFields（空）
    msg.extend_from_slice(&0xA288_8201u32.to_le_bytes());
    msg.extend_from_slice(&[0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88]);
    msg.extend_from_slice(&[0u8; 8]);
    let info: [u8; 4] = [0, 0, 0, 0]; // MsvAvEOL
    let offset = msg.len() + 8;
    msg.extend_from_slice(&(info.len() as u16).to_le_bytes());
    msg.extend_from_slice(&(info.len() as u16).to_le_bytes());
    msg.extend_from_slice(&(offset as u32).to_le_bytes());
    msg.extend_from_slice(&info);
    format!(
        "NTLM {}",
        base64::engine::general_purpose::STANDARD.encode(&msg)
    )
}

#[tokio::test]
async fn ntlm_performs_three_step_handshake() {
    let server = MockServer::start();
    let item = json!({
        "name": "ntlm",
        "type": "http-request",
        "request": {
            "method": "GET",
            "url": server.url("/ntlm/protected"),
            "headers": [],
            "body": { "mode": "none" },
            "auth": { "mode": "ntlm", "ntlm": {
                "username": "alice", "password": "secret", "domain": "CORP"
            }}
        }
    });
    let response = execute_request(input(item, &temp_dir("ntlm").to_string_lossy()))
        .await
        .unwrap();
    assert_eq!(response.status, 200, "errors={:?}", response.script_errors);
    let requests = server.requests();
    // 客户端直接带 Type1 出门 → 服务端 Type2 → 客户端 Type3，两步即可
    assert_eq!(requests.len(), 2, "NTLM 握手步数不对：{}", requests.len());
    let first = base64_decode(requests[0].header("authorization").trim_start_matches("NTLM ").trim())
        .expect("type1 base64");
    assert_eq!(u32::from_le_bytes([first[8], first[9], first[10], first[11]]), 1);
    let last_auth = requests.last().unwrap().header("authorization");
    let raw = base64_decode(last_auth.trim_start_matches("NTLM ").trim()).expect("type3 base64");
    assert_eq!(&raw[0..8], b"NTLMSSP\0");
    assert_eq!(
        u32::from_le_bytes([raw[8], raw[9], raw[10], raw[11]]),
        3
    );
    // 用户名与域名以 UTF-16LE 出现在 Type3 报文里
    let contains_utf16 = |needle: &str| {
        let bytes: Vec<u8> = needle
            .encode_utf16()
            .flat_map(|u| u.to_le_bytes())
            .collect();
        raw.windows(bytes.len()).any(|w| w == bytes.as_slice())
    };
    assert!(contains_utf16("alice"), "Type3 里没有用户名");
    assert!(contains_utf16("CORP"), "Type3 里没有域名");
}

#[tokio::test]
async fn oauth1_signs_authorization_header() {
    let server = MockServer::start();
    let item = json!({
        "name": "oauth1",
        "type": "http-request",
        "request": {
            "method": "GET",
            "url": server.url("/echo?a=1"),
            "headers": [],
            "body": { "mode": "none" },
            "auth": { "mode": "oauth1", "oauth1": {
                "consumerKey": "ck",
                "consumerSecret": "cs",
                "accessToken": "at",
                "accessTokenSecret": "ats",
                "signatureMethod": "HMAC-SHA1",
                "timestamp": "1600000000",
                "nonce": "fixednonce",
                "version": "1.0",
                "placement": "header"
            }}
        }
    });
    let response = execute_request(input(item, &temp_dir("oauth1").to_string_lossy()))
        .await
        .unwrap();
    assert_eq!(response.status, 200);
    let auth = server.requests()[0].header("authorization");
    assert!(auth.starts_with("OAuth "), "{auth}");
    assert!(auth.contains("oauth_consumer_key=\"ck\""), "{auth}");
    assert!(auth.contains("oauth_nonce=\"fixednonce\""), "{auth}");
    assert!(auth.contains("oauth_signature="), "{auth}");
}

#[tokio::test]
async fn oauth1_body_placement_writes_form_body() {
    let server = MockServer::start();
    let item = json!({
        "name": "oauth1-body",
        "type": "http-request",
        "request": {
            "method": "POST",
            "url": server.url("/echo"),
            "headers": [],
            "body": { "mode": "formUrlEncoded", "formUrlEncoded": [
                { "name": "field", "value": "v1", "enabled": true }
            ]},
            "auth": { "mode": "oauth1", "oauth1": {
                "consumerKey": "ck",
                "consumerSecret": "cs",
                "signatureMethod": "HMAC-SHA256",
                "timestamp": "1600000000",
                "nonce": "n1",
                "placement": "body"
            }}
        }
    });
    let response = execute_request(input(item, &temp_dir("oauth1-body").to_string_lossy()))
        .await
        .unwrap();
    assert_eq!(response.status, 200);
    let req = &server.requests()[0];
    assert_eq!(req.header("content-type"), "application/x-www-form-urlencoded");
    let body = String::from_utf8_lossy(&req.body).to_string();
    assert!(body.contains("field=v1"), "{body}");
    assert!(body.contains("oauth_signature="), "{body}");
    assert!(req.header("authorization").is_empty());
}

#[tokio::test]
async fn edgegrid_adds_eg1_authorization_header() {
    let server = MockServer::start();
    let item = json!({
        "name": "edgegrid",
        "type": "http-request",
        "request": {
            "method": "POST",
            "url": server.url("/identity-management/v1/users"),
            "headers": [{ "name": "content-type", "value": "application/json", "enabled": true }],
            "body": { "mode": "json", "json": "{\"a\":1}" },
            "auth": { "mode": "akamai-edgegrid", "akamaiEdgegrid": {
                "accessToken": "akab-access",
                "clientToken": "akab-client",
                "clientSecret": "s3cret",
                "nonce": "fixed-nonce",
                "timestamp": "20240102T03:04:05+0000",
                "headersToSign": "content-type"
            }}
        }
    });
    let response = execute_request(input(item, &temp_dir("edgegrid").to_string_lossy()))
        .await
        .unwrap();
    assert_eq!(response.status, 200, "errors={:?}", response.script_errors);
    let auth = server.requests()[0].header("authorization");
    assert!(
        auth.starts_with(
            "EG1-HMAC-SHA256 client_token=akab-client;access_token=akab-access;timestamp=20240102T03:04:05+0000;nonce=fixed-nonce;signature="
        ),
        "{auth}"
    );
}

// ---------------------------------------------------------------------------
// 代理：HTTP 代理收到的是 absolute-form 请求行（`GET http://host/path HTTP/1.1`），
// 所以直接把 mock server 当代理，用 path 就能判断请求有没有真的走代理。
// ---------------------------------------------------------------------------

fn proxy_options(url: &str, bypass: Option<&str>) -> bruno_core::RequestOptions {
    bruno_core::RequestOptions {
        proxy: Some(bruno_core::ProxyConfig {
            url: url.to_string(),
            bypass: bypass.map(|s| s.to_string()),
            username: None,
            password: None,
        }),
        ..Default::default()
    }
}

#[tokio::test]
async fn proxy_sends_absolute_form_request_line() {
    let server = MockServer::start();
    let target = server.url("/proxied");
    let item = json!({
        "name": "proxy",
        "type": "http-request",
        "request": { "method": "GET", "url": target, "headers": [], "body": { "mode": "none" } }
    });
    let mut req = input(item, &temp_dir("proxy").to_string_lossy());
    req.options = Some(proxy_options(&format!("http://127.0.0.1:{}", server.port), None));
    let response = execute_request(req).await.unwrap();
    assert_eq!(response.status, 200, "errors={:?}", response.script_errors);
    let seen = server.requests();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].path, target, "走代理时请求行必须是绝对地址");
}

#[tokio::test]
async fn proxy_bypass_falls_back_to_direct_request() {
    let server = MockServer::start();
    let target = server.url("/direct");
    let item = json!({
        "name": "bypass",
        "type": "http-request",
        "request": { "method": "GET", "url": target, "headers": [], "body": { "mode": "none" } }
    });
    let mut req = input(item, &temp_dir("proxy-bypass").to_string_lossy());
    // 代理地址故意填一个连不上的端口：bypass 生效时请求才能成功
    req.options = Some(proxy_options("http://127.0.0.1:9", Some("127.0.0.1,localhost")));
    let response = execute_request(req).await.unwrap();
    assert_eq!(response.status, 200, "errors={:?}", response.script_errors);
    assert_eq!(server.requests()[0].path, "/direct");
}

#[tokio::test]
async fn proxy_failure_is_reported_clearly() {
    let server = MockServer::start();
    let item = json!({
        "name": "dead-proxy",
        "type": "http-request",
        "request": { "method": "GET", "url": server.url("/x"), "headers": [], "body": { "mode": "none" } }
    });
    let mut req = input(item, &temp_dir("proxy-dead").to_string_lossy());
    req.options = Some(proxy_options("http://127.0.0.1:9", None));
    let response = execute_request(req).await.unwrap();
    // 连不上代理时返回错误响应而不是 panic，错误信息里要能看出是代理
    assert!(response.error.is_some(), "{:?}", response.status);
    assert!(server.requests().is_empty());
}

// ---------------------------------------------------------------------------
// 自签 HTTPS：起一个 rustls 服务端（证书在 tests/fixtures/），验证
//   1) 没有自定义 CA 时握手失败
//   2) 自定义 CA + keep_default_ca=false 时成功
//   3) verify_tls=false 时跳过校验也能成功
// ---------------------------------------------------------------------------

const TEST_CA_PEM: &str = include_str!("fixtures/ca.pem");
const TEST_CERT_PEM: &str = include_str!("fixtures/server.pem");
const TEST_KEY_PEM: &str = include_str!("fixtures/server.key");

/// 从 PEM 里取出第一段 base64 内容并解码（仓库里没有 pem 解析库）
fn pem_body(pem: &str, label: &str) -> Vec<u8> {
    let begin = format!("-----BEGIN {label}-----");
    let end = format!("-----END {label}-----");
    let text = pem
        .split_once(&begin)
        .and_then(|(_, rest)| rest.split_once(&end))
        .map(|(body, _)| body)
        .unwrap_or("");
    let compact: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    base64_decode(&compact).unwrap_or_default()
}

fn tls_server() -> u16 {
    use rustls::pki_types::{CertificateDer, PrivateKeyDer};
    use std::sync::Once;

    static INIT: Once = Once::new();
    INIT.call_once(|| {
        // 全进程只装一次默认 provider（ring）
        let _ = rustls::crypto::ring::default_provider().install_default();
    });

    // 叶子证书必须由 CA 签发：自签的 CA 证书当叶子用会被 rustls 拒掉（CaUsedAsEndEntity）
    let cert = CertificateDer::from(pem_body(TEST_CERT_PEM, "CERTIFICATE"));
    let key = PrivateKeyDer::try_from(pem_body(TEST_KEY_PEM, "PRIVATE KEY")).expect("private key");
    let config = rustls::ServerConfig::builder()
        .with_no_client_auth()
        .with_single_cert(vec![cert], key)
        .expect("server config");
    let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(config));

    let listener = TcpListener::bind("127.0.0.1:0").expect("bind tls");
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else { continue };
            let acceptor = acceptor.clone();
            std::thread::spawn(move || {
                let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
                rt.block_on(async move {
                    stream.set_nonblocking(true).ok()?;
                    let stream = tokio::net::TcpStream::from_std(stream).ok()?;
                    let Ok(mut tls) = acceptor.accept(stream).await else { return None };
                    use tokio::io::{AsyncReadExt, AsyncWriteExt};
                    let mut buf = [0u8; 4096];
                    let _ = tls.read(&mut buf).await;
                    let body = r#"{"ok":true,"tls":true}"#;
                    let response = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = tls.write_all(response.as_bytes()).await;
                    let _ = tls.flush().await;
                    Some(())
                });
            });
        }
    });
    port
}

fn tls_item(url: &str) -> Value {
    json!({
        "name": "tls",
        "type": "http-request",
        "request": { "method": "GET", "url": url, "headers": [], "body": { "mode": "none" } }
    })
}

#[tokio::test]
async fn self_signed_https_needs_trust_or_skip() {
    let port = tls_server();
    let url = format!("https://127.0.0.1:{port}/secure");

    // 1) 默认信任库不认识这张自签证书
    let mut req = input(tls_item(&url), &temp_dir("tls-none").to_string_lossy());
    req.options = Some(bruno_core::RequestOptions::default());
    let response = execute_request(req).await.unwrap();
    assert_eq!(response.status, 0, "应该有握手错误：{:?}", response.data);
    let error = response.error.unwrap_or_default().to_lowercase();
    assert!(
        error.contains("certificate") || error.contains("tls") || error.contains("handshake"),
        "错误信息要能看出是证书问题：{error}"
    );

    // 2) 自定义 CA，且不叠加内置根证书
    let mut req = input(tls_item(&url), &temp_dir("tls-ca").to_string_lossy());
    req.options = Some(bruno_core::RequestOptions {
        ca_pem: Some(TEST_CA_PEM.to_string()),
        keep_default_ca: Some(false),
        ..Default::default()
    });
    let response = execute_request(req).await.unwrap();
    assert_eq!(response.status, 200, "自定义 CA 应能验证通过：{:?}", response.error);
    assert_eq!(response.data["tls"], true);

    // 3) 直接跳过校验
    let mut req = input(tls_item(&url), &temp_dir("tls-skip").to_string_lossy());
    req.options = Some(bruno_core::RequestOptions {
        verify_tls: Some(false),
        ..Default::default()
    });
    let response = execute_request(req).await.unwrap();
    assert_eq!(response.status, 200, "verify_tls=false 时不应校验：{:?}", response.error);
}

// ---------------------------------------------------------------- GraphQL / 多文件 body

#[tokio::test]
async fn graphql_body_is_json_with_interpolated_variables() {
    let server = MockServer::start();
    let item = json!({
        "name": "gql",
        "type": "graphql-request",
        "request": {
            "method": "POST",
            "url": server.url("/graphql"),
            "headers": [],
            "body": {
                "mode": "graphql",
                "graphql": {
                    "query": "query User($id: ID!) { user(id: $id) { name } }",
                    "variables": "{\"id\": \"{{uid}}\"}"
                }
            }
        }
    });
    // 变量通过集合根变量注入，验证插值发生在 variables 上
    let dir = temp_dir("graphql");
    let mut req = input(item, &dir.to_string_lossy());
    req.collection = json!({
        "pathname": dir.to_string_lossy().replace('\\', "/"),
        "root": { "request": { "vars": { "req": [{ "name": "uid", "value": "42" }] } } }
    });
    let response = execute_request(req).await.unwrap();
    assert_eq!(response.status, 200, "errors={:?}", response.script_errors);

    let last = server.requests().last().cloned().unwrap();
    assert_eq!(last.header("content-type"), "application/json");
    let body: Value = serde_json::from_slice(&last.body).expect("body 必须是 JSON");
    assert!(body["query"].as_str().unwrap().contains("query User"), "{body}");
    assert_eq!(body["variables"]["id"], json!("42"));
}

#[tokio::test]
async fn graphql_invalid_variables_reports_clear_error() {
    let server = MockServer::start();
    let item = json!({
        "name": "gql-bad",
        "type": "graphql-request",
        "request": {
            "method": "POST",
            "url": server.url("/graphql"),
            "headers": [],
            "body": { "mode": "graphql", "graphql": { "query": "{ me }", "variables": "{oops" } }
        }
    });
    // 解析失败直接返回 Err（命令层会把它显示成请求错误），不发出半截请求
    let error = execute_request(input(item, &temp_dir("graphql-bad").to_string_lossy()))
        .await
        .err()
        .map(|e| format!("{e}"))
        .expect("非法 variables 应当报错");
    assert!(error.contains("GraphQL variables"), "{error}");
    assert!(server.requests().is_empty(), "解析失败不应发出请求");
}

#[tokio::test]
async fn file_body_with_multiple_selected_files_sends_multipart() {
    let server = MockServer::start();
    let dir = temp_dir("multi-file");
    std::fs::write(dir.join("a.txt"), "AAA").unwrap();
    std::fs::write(dir.join("b.txt"), "BBB").unwrap();
    let item = json!({
        "name": "multi",
        "type": "http-request",
        "request": {
            "method": "POST",
            "url": server.url("/upload"),
            "headers": [],
            "body": { "mode": "file", "file": [
                { "filePath": "a.txt", "selected": true },
                { "filePath": "b.txt", "selected": true }
            ]}
        }
    });
    let response = execute_request(input(item, &dir.to_string_lossy())).await.unwrap();
    assert_eq!(response.status, 200, "errors={:?}", response.script_errors);

    let last = server.requests().last().cloned().unwrap();
    assert!(
        last.header("content-type").starts_with("multipart/form-data"),
        "{}",
        last.header("content-type")
    );
    let body = String::from_utf8_lossy(&last.body).to_string();
    assert!(body.contains("a.txt") && body.contains("AAA"), "{body}");
    assert!(body.contains("b.txt") && body.contains("BBB"), "{body}");
    assert_eq!(body.matches("name=\"file\"").count(), 2, "{body}");
}

#[tokio::test]
async fn file_body_single_selected_still_sends_raw_bytes() {
    let server = MockServer::start();
    let dir = temp_dir("single-file");
    std::fs::write(dir.join("only.json"), r#"{"a":1}"#).unwrap();
    let item = json!({
        "name": "single",
        "type": "http-request",
        "request": {
            "method": "POST",
            "url": server.url("/upload"),
            "headers": [],
            "body": { "mode": "file", "file": [
                { "filePath": "only.json", "selected": true },
                { "filePath": "other.json", "selected": false }
            ]}
        }
    });
    let response = execute_request(input(item, &dir.to_string_lossy())).await.unwrap();
    assert_eq!(response.status, 200);
    let last = server.requests().last().cloned().unwrap();
    // 未声明 contentType 时按扩展名推断
    assert_eq!(last.header("content-type"), "application/json");
    assert_eq!(String::from_utf8_lossy(&last.body), r#"{"a":1}"#);
}

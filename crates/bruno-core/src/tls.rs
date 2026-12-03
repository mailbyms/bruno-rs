//! WS / gRPC 共用的 TLS 配置与代理隧道。
//!
//! HTTP 引擎（`runner.rs`）走 reqwest，TLS 与代理都由 reqwest 处理；
//! WS（tokio-tungstenite）和 gRPC（tonic）没有那层封装，需要自己给：
//!
//! - **自定义 CA / 跳过校验**：与偏好设置 `request.customCaCertificate`、
//!   `request.sslVerification`、`request.keepDefaultCaCertificates` 语义一致。
//! - **HTTP 代理**：两者都只支持 `http://` 代理，方法是先跟代理建 TCP、
//!   发 `CONNECT host:port HTTP/1.1`，拿到 `200` 后把这条连接当成直连流。
//!   SOCKS 代理不在这里处理（reqwest 的 HTTP 路径走 socks 由 reqwest 自己负责）。
//!
//! `None` 的返回值表示「用调用方的默认配置」，不要自己造一套空配置去替换，
//! 否则默认信任库会丢。

use std::sync::Arc;

use anyhow::anyhow;

/// WS / gRPC 建连需要的传输配置（HTTP 请求由 reqwest 自己处理）
#[derive(Debug, Clone, Default)]
pub struct Transport {
    pub tls: TlsSettings,
    pub proxy: Option<crate::runner::ProxyConfig>,
}

impl Transport {
    /// 全默认：调用方可以走各自库的原始路径
    pub fn is_default(&self) -> bool {
        self.proxy.is_none() && self.tls.is_default()
    }

    /// 从 HTTP 请求同一份 `RequestOptions` 里取，保证三个传输行为一致
    pub fn from_options(options: Option<&crate::runner::RequestOptions>) -> Self {
        let Some(options) = options else {
            return Self::default();
        };
        Self {
            tls: TlsSettings {
                verify: options.verify_tls.unwrap_or(true),
                ca_pem: options.ca_pem.clone(),
                keep_default_ca: options.keep_default_ca,
            },
            proxy: options.proxy.clone(),
        }
    }
}

/// 与 `RequestOptions` 对齐的 TLS/代理子集
#[derive(Debug, Clone)]
pub struct TlsSettings {
    pub verify: bool,
    pub ca_pem: Option<String>,
    pub keep_default_ca: Option<bool>,
}

impl Default for TlsSettings {
    /// 默认就是「校验开启、无自定义 CA」——注意不是 `bool::default()`
    fn default() -> Self {
        Self {
            verify: true,
            ca_pem: None,
            keep_default_ca: None,
        }
    }
}

impl TlsSettings {
    /// 是否需要自定义 rustls 配置：全默认时返回 false，调用方走原路径
    pub fn is_default(&self) -> bool {
        self.verify
            && self.ca_pem.as_deref().map(str::trim).unwrap_or("").is_empty()
            && self.keep_default_ca != Some(false)
    }
}

/// 构建 rustls 客户端配置；全默认且 `force == false` 时返回 `Ok(None)`。
///
/// `force` 用于「必须自己铺连接」的场景（例如同时配了代理）：这时即使 TLS
/// 是默认设置也得给出一份带 webpki 根证书的配置，否则 https 会退化成明文。
pub fn client_config(
    settings: &TlsSettings,
    force: bool,
) -> anyhow::Result<Option<Arc<rustls::ClientConfig>>> {
    if settings.is_default() && !force {
        return Ok(None);
    }
    // ring 作为 crypto provider：整个进程可能已经装过，重复安装直接忽略
    let _ = rustls::crypto::ring::default_provider().install_default();

    let mut roots = rustls::RootCertStore::empty();
    if settings.keep_default_ca != Some(false) {
        roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    }
    if let Some(pem) = settings.ca_pem.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        let mut added = 0usize;
        for cert in rustls_pemfile_certs(pem) {
            roots
                .add(cert)
                .map_err(|e| anyhow!("自定义 CA 证书无效：{e}"))?;
            added += 1;
        }
        if added == 0 {
            return Err(anyhow!("自定义 CA 文件里没有找到 CERTIFICATE 段落（需要 PEM 格式）"));
        }
    }

    let config = if settings.verify {
        rustls::ClientConfig::builder()
            .with_root_certificates(roots)
            .with_no_client_auth()
    } else {
        // 跳过校验时 root store 不参与，直接挂在 danger 分支上
        rustls::ClientConfig::builder()
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(NoVerify::new()))
            .with_no_client_auth()
    };
    Ok(Some(Arc::new(config)))
}

/// 从 PEM 文本里取所有 CERTIFICATE（仓库里没有 pem 解析库，手写足够）
fn rustls_pemfile_certs(pem: &str) -> Vec<rustls::pki_types::CertificateDer<'static>> {
    const BEGIN: &str = "-----BEGIN CERTIFICATE-----";
    const END: &str = "-----END CERTIFICATE-----";
    let mut out = Vec::new();
    let mut rest = pem;
    while let Some((_, after)) = rest.split_once(BEGIN) {
        let Some((body, tail)) = after.split_once(END) else {
            break;
        };
        let compact: String = body.chars().filter(|c| !c.is_whitespace()).collect();
        if let Ok(der) = base64_decode(&compact) {
            out.push(rustls::pki_types::CertificateDer::from(der));
        }
        rest = tail;
    }
    out
}

fn base64_decode(text: &str) -> Result<Vec<u8>, ()> {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD
        .decode(text)
        .map_err(|_| ())
}

/// `sslVerification = false` 时用的「什么都接受」校验器。
///
/// 只跳过证书链校验，仍然做正常的 TLS 握手（与服务端协商密钥），
/// 与 curl -k / reqwest `danger_accept_invalid_certs` 的语义一致。
#[derive(Debug)]
struct NoVerify {
    provider: Arc<rustls::crypto::CryptoProvider>,
}

impl NoVerify {
    fn new() -> Self {
        Self {
            provider: rustls::crypto::CryptoProvider::get_default()
                .cloned()
                .unwrap_or_else(|| Arc::new(rustls::crypto::ring::default_provider())),
        }
    }
}

impl rustls::client::danger::ServerCertVerifier for NoVerify {
    fn verify_server_cert(
        &self,
        _end_entity: &rustls::pki_types::CertificateDer<'_>,
        _intermediates: &[rustls::pki_types::CertificateDer<'_>],
        _server_name: &rustls::pki_types::ServerName<'_>,
        _ocsp_response: &[u8],
        _now: rustls::pki_types::UnixTime,
    ) -> Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        Ok(rustls::client::danger::ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &rustls::pki_types::CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &rustls::pki_types::CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}

// ============================================================================
// HTTP 代理隧道
// ============================================================================

/// 代理配置子集（`url` 只支持 http://）
#[derive(Debug, Clone)]
pub struct ProxyTunnel {
    /// `host:port`
    pub authority: String,
    /// 代理自身的 Basic 认证头，若有
    pub auth_header: Option<String>,
}

impl ProxyTunnel {
    /// 从 `ProxyConfig` 里取；非 http(s) 代理返回带说明的错误
    pub fn from_config(proxy: &crate::runner::ProxyConfig) -> Result<Option<Self>, String> {
        let url = proxy.url.trim();
        if url.is_empty() {
            return Ok(None);
        }
        let lower = url.to_ascii_lowercase();
        if !(lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("//")) {
            return Err(format!(
                "WebSocket / gRPC 只支持 http 代理，当前配置是 `{url}`（SOCKS 代理仅 HTTP 请求可用）"
            ));
        }
        let without_scheme = url
            .split_once("://")
            .map(|(_, rest)| rest)
            .unwrap_or(url)
            .trim_end_matches('/');
        let authority = without_scheme
            .split('/')
            .next()
            .unwrap_or(without_scheme)
            .to_string();
        if authority.is_empty() {
            return Err(format!("代理地址缺少主机名：`{url}`"));
        }
        let auth_header = proxy.username.as_deref().filter(|u| !u.is_empty()).map(|user| {
            use base64::Engine as _;
            let pass = proxy.password.as_deref().unwrap_or("");
            let token = base64::engine::general_purpose::STANDARD.encode(format!("{user}:{pass}"));
            format!("Proxy-Authorization: Basic {token}\r\n")
        });
        Ok(Some(Self { authority, auth_header }))
    }

    /// 与代理建 TCP 并完成 CONNECT，返回已连到目标的流
    pub async fn connect(
        &self,
        host: &str,
        port: u16,
    ) -> std::io::Result<tokio::net::TcpStream> {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let mut stream = tokio::net::TcpStream::connect(&self.authority).await?;
        let mut request = format!(
            "CONNECT {host}:{port} HTTP/1.1\r\nHost: {host}:{port}\r\nProxy-Connection: keep-alive\r\n"
        );
        if let Some(auth) = &self.auth_header {
            request.push_str(auth);
        }
        request.push_str("\r\n");
        stream.write_all(request.as_bytes()).await?;
        stream.flush().await?;

        // 读响应头（代理可能先返回 100 以外的任何状态）
        let mut buf = Vec::new();
        let mut chunk = [0u8; 1024];
        loop {
            let n = stream.read(&mut chunk).await?;
            if n == 0 {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::UnexpectedEof,
                    "代理在 CONNECT 阶段关闭了连接",
                ));
            }
            buf.extend_from_slice(&chunk[..n]);
            if buf.windows(4).any(|w| w == b"\r\n\r\n") {
                break;
            }
            if buf.len() > 16 * 1024 {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "代理 CONNECT 响应头过长",
                ));
            }
        }
        let head = String::from_utf8_lossy(&buf);
        let status = head
            .split_whitespace()
            .nth(1)
            .and_then(|s| s.parse::<u16>().ok())
            .unwrap_or(0);
        if status != 200 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::ConnectionRefused,
                format!("代理拒绝了 CONNECT（{status}）：{}", head.lines().next().unwrap_or("")),
            ));
        }
        Ok(stream)
    }
}

// ============================================================================
// gRPC 用 connector：代理隧道 + 自带 TLS
// ============================================================================

/// tonic 的 `connect_with_connector` 要一个 `Service<Uri>`；这里把
/// 「TCP（或代理隧道）+ 可选 rustls 握手」包成一个流给它。
#[derive(Clone)]
pub struct TunnelConnector {
    pub proxy: Option<ProxyTunnel>,
    pub tls: Option<Arc<rustls::ClientConfig>>,
}

/// 可能是裸 TCP，也可能是 TLS 之后的 TCP
pub enum TunnelStream {
    Plain(tokio::net::TcpStream),
    Tls(Box<tokio_rustls::client::TlsStream<tokio::net::TcpStream>>),
}

impl tokio::io::AsyncRead for TunnelStream {
    fn poll_read(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &mut tokio::io::ReadBuf<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        match self.get_mut() {
            TunnelStream::Plain(s) => std::pin::Pin::new(s).poll_read(cx, buf),
            TunnelStream::Tls(s) => std::pin::Pin::new(s.as_mut()).poll_read(cx, buf),
        }
    }
}

impl tokio::io::AsyncWrite for TunnelStream {
    fn poll_write(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        data: &[u8],
    ) -> std::task::Poll<std::io::Result<usize>> {
        match self.get_mut() {
            TunnelStream::Plain(s) => std::pin::Pin::new(s).poll_write(cx, data),
            TunnelStream::Tls(s) => std::pin::Pin::new(s.as_mut()).poll_write(cx, data),
        }
    }

    fn poll_flush(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        match self.get_mut() {
            TunnelStream::Plain(s) => std::pin::Pin::new(s).poll_flush(cx),
            TunnelStream::Tls(s) => std::pin::Pin::new(s.as_mut()).poll_flush(cx),
        }
    }

    fn poll_shutdown(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        match self.get_mut() {
            TunnelStream::Plain(s) => std::pin::Pin::new(s).poll_shutdown(cx),
            TunnelStream::Tls(s) => std::pin::Pin::new(s.as_mut()).poll_shutdown(cx),
        }
    }
}

impl tower_service::Service<http::Uri> for TunnelConnector {
    // tonic 0.14 用的是 hyper 的 IO trait，TokioIo 负责适配
    type Response = hyper_util::rt::TokioIo<TunnelStream>;
    type Error = std::io::Error;
    type Future = std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<hyper_util::rt::TokioIo<TunnelStream>, std::io::Error>> + Send>,
    >;

    fn poll_ready(
        &mut self,
        _cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Result<(), Self::Error>> {
        std::task::Poll::Ready(Ok(()))
    }

    fn call(&mut self, uri: http::Uri) -> Self::Future {
        let proxy = self.proxy.clone();
        let tls = self.tls.clone();
        Box::pin(async move {
            let scheme = uri.scheme_str().unwrap_or("http").to_string();
            let host = uri
                .host()
                .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, "缺少主机名"))?
                .to_string();
            let port = uri.port_u16().unwrap_or(if scheme == "https" { 443 } else { 80 });

            let tcp = match &proxy {
                Some(tunnel) => tunnel.connect(&host, port).await?,
                None => tokio::net::TcpStream::connect((host.as_str(), port)).await?,
            };
            let Some(config) = tls.filter(|_| scheme == "https") else {
                return Ok(hyper_util::rt::TokioIo::new(TunnelStream::Plain(tcp)));
            };
            let server_name = rustls::pki_types::ServerName::try_from(host.clone())
                .map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidInput, "TLS 主机名无效"))?;
            let stream = tokio_rustls::TlsConnector::from(config)
                .connect(server_name, tcp)
                .await?;
            Ok(hyper_util::rt::TokioIo::new(TunnelStream::Tls(Box::new(stream))))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pem_parsing_handles_crlf_and_whitespace() {
        let pem = "\r\n-----BEGIN CERTIFICATE-----\r\nAAEC\r\nAwQF\r\n-----END CERTIFICATE-----\r\n";
        let certs = rustls_pemfile_certs(pem);
        assert_eq!(certs.len(), 1);
        assert_eq!(certs[0].as_ref(), &[0, 1, 2, 3, 4, 5]);
    }

    #[test]
    fn tls_settings_default_detection() {
        assert!(TlsSettings { verify: true, ..Default::default() }.is_default());
        assert!(!TlsSettings { verify: false, ..Default::default() }.is_default());
        assert!(!TlsSettings { verify: true, ca_pem: Some("x".into()), ..Default::default() }.is_default());
        assert!(!TlsSettings {
            verify: true,
            keep_default_ca: Some(false),
            ..Default::default()
        }
        .is_default());
    }

    #[test]
    fn proxy_tunnel_parses_authority_and_auth() {
        let proxy = crate::runner::ProxyConfig {
            url: "http://127.0.0.1:7890/".into(),
            bypass: None,
            username: Some("u".into()),
            password: Some("p".into()),
        };
        let tunnel = ProxyTunnel::from_config(&proxy).unwrap().expect("应识别为 http 代理");
        assert_eq!(tunnel.authority, "127.0.0.1:7890");
        assert!(tunnel.auth_header.unwrap().contains("Basic dTpw"));

        let socks = crate::runner::ProxyConfig {
            url: "socks5://127.0.0.1:1080".into(),
            ..Default::default()
        };
        assert!(ProxyTunnel::from_config(&socks).is_err());

        let empty = crate::runner::ProxyConfig::default();
        assert!(ProxyTunnel::from_config(&empty).unwrap().is_none());
    }
}

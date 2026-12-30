//! mihomo REST API 客户端（控制端口，回环 + Bearer secret）。

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use tokio::sync::mpsc;

use super::rule_runtime::{ExpectedImport, ImportStatus, LiveProvider, LiveRule};
use crate::dto::ProxyGroupInfo;
use crate::dto::TrafficPoint;

/// mihomo 单条活动连接。
#[derive(Debug, Clone, Default)]
#[allow(dead_code)]
pub struct ConnectionInfo {
    /// 连接 id
    pub id: String,
    /// 目标域名（可能为空）
    pub host: String,
    /// 目标 IP
    pub destination_ip: String,
    /// 代理链（组名/节点名）
    pub chains: Vec<String>,
    /// 命中的规则
    pub rule: String,
    /// 规则内容
    pub rule_payload: String,
    /// 上行累计字节
    pub upload: u64,
    /// 下行累计字节
    pub download: u64,
    /// 本机来源（`地址:端口`）
    pub source: String,
    /// 建立时间（Unix 毫秒）
    pub started: i64,
}
use crate::error::{CmdResult, CommandError};

/// 等待核心转发的结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Forwarding {
    /// 已开始转发
    Ready,
    /// 到了上限仍未开始
    Late,
    /// 用户取消了连接
    Cancelled,
}

/// mihomo 控制 API。
#[derive(Clone)]
pub struct MihomoApi {
    port: u16,
    secret: String,
    client: reqwest::Client,
    timeout: Duration,
}

#[derive(serde::Deserialize)]
struct RunningConfig {
    tun: RunningTun,
}

#[derive(serde::Deserialize)]
struct RunningTun {
    enable: bool,
    #[serde(rename = "auto-route")]
    auto_route: bool,
}

impl MihomoApi {
    /// 创建客户端（自动绕过系统代理，避免自环）。
    pub fn new(port: u16, secret: String) -> Self {
        let client = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap_or_default();
        Self {
            port,
            secret,
            client,
            timeout: Duration::from_secs(10),
        }
    }

    fn url(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}{path}", self.port)
    }

    fn request(&self, method: reqwest::Method, path: &str) -> reqwest::RequestBuilder {
        self.authorized(method, path).timeout(self.timeout)
    }

    fn authorized(&self, method: reqwest::Method, path: &str) -> reqwest::RequestBuilder {
        let builder = self.client.request(method, self.url(path));
        if self.secret.is_empty() {
            builder
        } else {
            builder.bearer_auth(&self.secret)
        }
    }

    /// 打开持续推送的接口。总时限会掐断正文，这里不能设。
    async fn subscribe(&self, path: &str) -> CmdResult<JsonLines> {
        let response = self
            .authorized(reqwest::Method::GET, path)
            .send()
            .await?
            .error_for_status()?;
        Ok(JsonLines {
            response,
            buffer: Vec::new(),
        })
    }

    /// 读取全部活动连接（用于分流流量统计与 AI 平台识别）。
    pub async fn connections(&self) -> CmdResult<Vec<ConnectionInfo>> {
        let response = self
            .request(reqwest::Method::GET, "/connections")
            .send()
            .await?;
        if !response.status().is_success() {
            return Err(CommandError::new(
                "mihomo",
                format!("获取连接失败：HTTP {}", response.status()),
            ));
        }
        let value: serde_json::Value = response.json().await?;
        let mut result = Vec::new();
        let Some(items) = value
            .get("connections")
            .and_then(serde_json::Value::as_array)
        else {
            return Ok(result);
        };
        for item in items {
            let metadata = item.get("metadata");
            let field = |name: &str| {
                metadata
                    .and_then(|meta| meta.get(name))
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("")
                    .to_string()
            };
            result.push(ConnectionInfo {
                id: item
                    .get("id")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                host: field("host"),
                destination_ip: field("destinationIP"),
                chains: item
                    .get("chains")
                    .and_then(serde_json::Value::as_array)
                    .map(|chains| {
                        chains
                            .iter()
                            .filter_map(serde_json::Value::as_str)
                            .map(str::to_string)
                            .collect()
                    })
                    .unwrap_or_default(),
                rule: item
                    .get("rule")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                rule_payload: item
                    .get("rulePayload")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                upload: item
                    .get("upload")
                    .and_then(serde_json::Value::as_u64)
                    .unwrap_or(0),
                download: item
                    .get("download")
                    .and_then(serde_json::Value::as_u64)
                    .unwrap_or(0),
                source: format!("{}:{}", field("sourceIP"), field("sourcePort")),
                started: item
                    .get("start")
                    .and_then(serde_json::Value::as_str)
                    .and_then(|start| chrono::DateTime::parse_from_rfc3339(start).ok())
                    .map_or(0, |start| start.timestamp_millis()),
            });
        }
        Ok(result)
    }

    /// 获取核心版本。
    pub async fn version(&self) -> CmdResult<String> {
        let response = self
            .request(reqwest::Method::GET, "/version")
            .send()
            .await?;
        if !response.status().is_success() {
            return Err(CommandError::new(
                "mihomo",
                format!("获取版本失败：HTTP {}", response.status()),
            ));
        }
        let value: serde_json::Value = response.json().await?;
        Ok(value
            .get("version")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("unknown")
            .to_string())
    }

    /// `/configs` 返回实际监听状态；TUN 初始化失败时，控制 API 仍可能可用。
    pub async fn tun_active(&self) -> CmdResult<bool> {
        let config: RunningConfig = self
            .request(reqwest::Method::GET, "/configs")
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        Ok(config.tun.enable && config.tun.auto_route)
    }

    /// 运行中改用 gVisor 协议栈，核心会重建 TUN 网卡，其他设置不变。
    pub async fn use_gvisor_stack(&self) -> CmdResult<()> {
        self.request(reqwest::Method::PATCH, "/configs")
            .json(&serde_json::json!({"tun": {"enable": true, "stack": "gvisor"}}))
            .send()
            .await?
            .error_for_status()?;
        Ok(())
    }

    /// 从认证的回环接口读取真实规则与内联内容。
    pub(super) async fn verify_import(&self, expected: &ExpectedImport) -> CmdResult<ImportStatus> {
        #[derive(serde::Deserialize)]
        struct Mode {
            mode: String,
        }
        #[derive(serde::Deserialize)]
        struct Rules {
            rules: Vec<LiveRule>,
        }
        #[derive(serde::Deserialize)]
        struct Providers {
            providers: BTreeMap<String, LiveProvider>,
        }

        let (mode, rules, providers): (Mode, Rules, Providers) = tokio::try_join!(
            self.get_json("/configs"),
            self.get_json("/rules"),
            self.get_json("/providers/rules"),
        )?;
        Ok(expected.verify(&mode.mode, &rules.rules, &providers.providers))
    }

    async fn get_json<T: serde::de::DeserializeOwned>(&self, path: &str) -> CmdResult<T> {
        Ok(self
            .request(reqwest::Method::GET, path)
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?)
    }

    /// 控制服务比监听器先启动，短时间内允许 TUN 仍在安装路由。
    #[cfg(test)]
    pub async fn wait_tun_ready(&self, timeout: Duration) -> bool {
        tokio::time::timeout(timeout, async {
            loop {
                if matches!(self.tun_active().await, Ok(true)) {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
        })
        .await
        .is_ok()
    }

    /// 等核心开始转发。
    ///
    /// 首次下载规则集期间，核心已监听端口，但会断开所有连接（HTTP 代理回 502）。
    /// 经代理访问它自己的控制接口，有应答才算开始转发。不带密钥，因此 401 也是应答。
    pub async fn wait_forwarding(
        &self,
        mixed_port: u16,
        limit: Duration,
        cancelled: impl Fn() -> bool,
    ) -> Forwarding {
        let client =
            reqwest::Proxy::http(format!("http://127.0.0.1:{mixed_port}")).and_then(|proxy| {
                reqwest::Client::builder()
                    .proxy(proxy)
                    .timeout(Duration::from_secs(2))
                    .build()
            });
        let Ok(client) = client else {
            return Forwarding::Late;
        };
        let deadline = Instant::now() + limit;
        loop {
            if cancelled() {
                return Forwarding::Cancelled;
            }
            let reply = client.get(self.url("/version")).send().await;
            if reply.is_ok_and(|reply| reply.status() != reqwest::StatusCode::BAD_GATEWAY) {
                return Forwarding::Ready;
            }
            if Instant::now() >= deadline {
                return Forwarding::Late;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    /// 热更新配置（PUT /configs?force=true）。
    #[allow(dead_code)]
    pub async fn put_config(&self, yaml: &str) -> CmdResult<()> {
        let response = self
            .request(reqwest::Method::PUT, "/configs?force=true")
            .header(reqwest::header::CONTENT_TYPE, "application/yaml")
            .body(yaml.to_string())
            .send()
            .await?;
        if response.status().is_success() {
            Ok(())
        } else {
            Err(CommandError::new(
                "mihomo",
                format!("热更新配置失败：HTTP {}", response.status()),
            )
            .with_detail(response.text().await.unwrap_or_default()))
        }
    }

    /// 切换代理组选中项。
    pub async fn select_proxy(&self, group: &str, name: &str) -> CmdResult<()> {
        let path = format!("/proxies/{}", encode_segment(group));
        let response = self
            .request(reqwest::Method::PUT, &path)
            .json(&serde_json::json!({ "name": name }))
            .send()
            .await?;
        if response.status().is_success() {
            Ok(())
        } else {
            Err(CommandError::new(
                "mihomo",
                format!("切换代理组「{group}」失败：HTTP {}", response.status()),
            ))
        }
    }

    /// 测试某个代理/组的延迟（毫秒）。
    pub async fn delay(&self, name: &str, url: &str, timeout_ms: u32) -> CmdResult<u32> {
        let path = format!(
            "/proxies/{}/delay?url={}&timeout={}",
            encode_segment(name),
            encode_segment(url),
            timeout_ms
        );
        let response = self.request(reqwest::Method::GET, &path).send().await?;
        let status = response.status();
        let body = response.text().await.unwrap_or_default();
        if !status.is_success() {
            return Err(
                CommandError::new("mihomo", format!("延迟测试失败：HTTP {status}"))
                    .with_detail(body),
            );
        }
        let value: serde_json::Value = serde_json::from_str(&body)?;
        value
            .get("delay")
            .and_then(serde_json::Value::as_u64)
            .map(|delay| delay as u32)
            .ok_or_else(|| CommandError::new("mihomo", "延迟响应缺少 delay 字段"))
    }

    /// provider 成员通常不在 /proxies 中。两种请求共用单节点的五秒预算。
    pub(super) async fn node_delay(
        &self,
        name: &str,
        url: &str,
        provider: bool,
    ) -> Result<u32, crate::dto::NodeStatus> {
        use crate::dto::NodeStatus;
        let name = encode_segment(name);
        let provider_path = format!(
            "/providers/proxies/{}/{name}/healthcheck",
            labvpn_core::rules::names::PROVIDER_SUB
        );
        let proxy_path = format!("/proxies/{name}/delay");
        let paths = if provider {
            [&provider_path, &proxy_path]
        } else {
            [&proxy_path, &provider_path]
        };
        tokio::time::timeout(Duration::from_secs(5), async {
            for path in paths {
                let response = self
                    .request(reqwest::Method::GET, path)
                    .query(&[("url", url), ("timeout", "5000")])
                    .send()
                    .await
                    .map_err(|_| NodeStatus::Error)?;
                match response.status().as_u16() {
                    404 => continue,
                    408 | 504 => return Err(NodeStatus::Timeout),
                    200 => {
                        #[derive(serde::Deserialize)]
                        struct Delay {
                            delay: u32,
                        }
                        let delay = response
                            .json::<Delay>()
                            .await
                            .map_err(|_| NodeStatus::Error)?
                            .delay;
                        return if delay == 0 {
                            Err(NodeStatus::Timeout)
                        } else {
                            Ok(delay)
                        };
                    }
                    _ => return Err(NodeStatus::Error),
                }
            }
            Err(NodeStatus::Error)
        })
        .await
        .unwrap_or(Err(NodeStatus::Timeout))
    }

    /// 只查询一个组，避免每次列节点都反序列化所有历史。
    pub(super) async fn current(&self, group: &str) -> Option<String> {
        #[derive(serde::Deserialize)]
        struct Choice {
            now: Option<String>,
        }
        let path = format!("/proxies/{}", encode_segment(group));
        tokio::time::timeout(Duration::from_secs(1), self.get_json::<Choice>(&path))
            .await
            .ok()?
            .ok()?
            .now
    }

    /// 读取全部代理组。
    pub async fn proxy_groups(&self) -> CmdResult<Vec<ProxyGroupInfo>> {
        let response = self
            .request(reqwest::Method::GET, "/proxies")
            .send()
            .await?;
        if !response.status().is_success() {
            return Err(CommandError::new(
                "mihomo",
                format!("读取代理组失败：HTTP {}", response.status()),
            ));
        }
        let value: serde_json::Value = response.json().await?;
        let Some(proxies) = value.get("proxies").and_then(serde_json::Value::as_object) else {
            return Ok(Vec::new());
        };
        let mut groups = Vec::new();
        for (name, proxy) in proxies {
            let kind = proxy
                .get("type")
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default();
            if !matches!(kind, "Selector" | "URLTest" | "Fallback" | "LoadBalance") {
                continue;
            }
            let all = proxy
                .get("all")
                .and_then(serde_json::Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(serde_json::Value::as_str)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default();
            let now = proxy
                .get("now")
                .and_then(serde_json::Value::as_str)
                .map(str::to_string);
            let delay = proxy
                .get("history")
                .and_then(serde_json::Value::as_array)
                .and_then(|history| history.last())
                .and_then(|entry| entry.get("delay"))
                .and_then(serde_json::Value::as_u64)
                .map(|delay| delay as u32);
            groups.push(ProxyGroupInfo {
                name: name.clone(),
                kind: kind.to_string(),
                now,
                all,
                delay,
            });
        }
        groups.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(groups)
    }

    /// 订阅核心日志，直到某一行给出结果；与配置的日志级别无关。
    pub async fn first_log<T>(&self, pick: impl Fn(&str) -> Option<T>) -> Option<T> {
        #[derive(serde::Deserialize)]
        struct Line {
            payload: String,
        }
        let mut lines = self.subscribe("/logs?level=info").await.ok()?;
        while let Some(line) = lines.next::<Line>().await {
            if let Some(found) = pick(&line.payload) {
                return Some(found);
            }
        }
        None
    }

    /// 订阅流量流（mihomo `/traffic`，每秒一条）。任务结束条件由调用方 abort。
    pub async fn stream_traffic(&self, sender: mpsc::Sender<(u64, u64)>) {
        #[derive(serde::Deserialize)]
        struct Speed {
            #[serde(default)]
            up: u64,
            #[serde(default)]
            down: u64,
        }
        let mut lines = match self.subscribe("/traffic").await {
            Ok(lines) => lines,
            Err(err) => {
                log::warn!("订阅流量失败: {err}");
                return;
            }
        };
        while let Some(speed) = lines.next::<Speed>().await {
            if sender.send((speed.up, speed.down)).await.is_err() {
                return;
            }
        }
    }
}

/// 每行一个 JSON 的持续响应。
struct JsonLines {
    response: reqwest::Response,
    buffer: Vec<u8>,
}

impl JsonLines {
    /// 下一条；跳过解析不了的行，响应结束时为 `None`。
    async fn next<T: serde::de::DeserializeOwned>(&mut self) -> Option<T> {
        loop {
            while let Some(end) = self.buffer.iter().position(|byte| *byte == b'\n') {
                let line: Vec<u8> = self.buffer.drain(..=end).collect();
                if let Ok(value) = serde_json::from_slice(&line) {
                    return Some(value);
                }
            }
            let chunk = self.response.chunk().await.ok()??;
            self.buffer.extend_from_slice(&chunk);
        }
    }
}

/// 对 URL 路径片段做百分号编码（代理组名含 emoji/中文/空格）。
pub fn encode_segment(input: &str) -> String {
    let mut output = String::with_capacity(input.len() * 3);
    for byte in input.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                output.push(byte as char)
            }
            _ => output.push_str(&format!("%{byte:02X}")),
        }
    }
    output
}

/// 构造流量点（累计值由调用方维护）。
pub fn traffic_point(up: u64, down: u64, up_total: u64, down_total: u64) -> TrafficPoint {
    TrafficPoint {
        up,
        down,
        up_total,
        down_total,
        ts: chrono::Local::now().format("%H:%M:%S").to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    async fn controller(
        replies: &[(&'static str, &'static str)],
    ) -> (MihomoApi, tokio::task::JoinHandle<()>) {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let api = MihomoApi::new(listener.local_addr().unwrap().port(), "test-secret".into());
        let replies = replies.to_vec();
        let task = tokio::spawn(async move {
            for (path, body) in replies {
                let mut stream = tokio::time::timeout(Duration::from_secs(3), async {
                    loop {
                        let (mut stream, _) = listener.accept().await.unwrap();
                        let mut lines = BufReader::new(&mut stream).lines();
                        // 其他测试可能只连接端口探测，不发送 HTTP 请求。
                        let Some(request) = lines.next_line().await.unwrap() else {
                            continue;
                        };
                        assert_eq!(request, format!("GET {path} HTTP/1.1"));
                        let mut authorized = false;
                        while let Some(line) = lines.next_line().await.unwrap() {
                            if line.is_empty() {
                                break;
                            }
                            authorized |=
                                line.eq_ignore_ascii_case("authorization: Bearer test-secret");
                        }
                        assert!(authorized);
                        break stream;
                    }
                })
                .await
                .unwrap();
                let reply = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                stream.write_all(reply.as_bytes()).await.unwrap();
            }
        });
        (api, task)
    }

    #[tokio::test]
    async fn responding_controller_without_tun_is_not_ready() {
        let (api, server) = controller(&[
            ("/version", r#"{"version":"v1.19.32"}"#),
            ("/configs", r#"{"tun":{"enable":false,"auto-route":false}}"#),
        ])
        .await;
        assert_eq!(api.version().await.unwrap(), "v1.19.32");
        assert!(!api.wait_tun_ready(Duration::from_millis(500)).await);
        server.await.unwrap();
    }

    #[tokio::test]
    async fn waits_for_tun_to_finish_loading() {
        let (api, server) = controller(&[
            ("/configs", r#"{"tun":{"enable":true,"auto-route":false}}"#),
            ("/configs", r#"{"tun":{"enable":true,"auto-route":true}}"#),
        ])
        .await;
        assert!(api.wait_tun_ready(Duration::from_secs(3)).await);
        server.await.unwrap();
    }

    #[tokio::test]
    async fn switching_the_stack_keeps_other_tun_settings() {
        use tokio::io::AsyncReadExt;

        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let api = MihomoApi::new(listener.local_addr().unwrap().port(), "test-secret".into());
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut request = String::new();
            while !request.contains("}}") {
                let mut chunk = [0; 1024];
                let read = stream.read(&mut chunk).await.unwrap();
                assert_ne!(read, 0, "{request}");
                request.push_str(std::str::from_utf8(&chunk[..read]).unwrap());
            }
            stream
                .write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n")
                .await
                .unwrap();
            request
        });
        api.use_gvisor_stack().await.unwrap();
        let request = server.await.unwrap();
        let (head, body) = request.split_once("\r\n\r\n").unwrap();
        assert!(head.starts_with("PATCH /configs HTTP/1.1"), "{head}");
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(body).unwrap(),
            serde_json::json!({"tun": {"enable": true, "stack": "gvisor"}})
        );
    }

    #[tokio::test]
    async fn missing_tun_status_is_not_an_explicit_failure() {
        let (api, server) = controller(&[("/configs", r#"{"mode":"rule"}"#)]).await;
        assert!(api.tun_active().await.is_err());
        server.await.unwrap();
    }

    /// 模拟混合端口：先按核心载入规则集时的行为回 502，再放行到控制接口。
    async fn mixed_port(refusals: usize) -> (u16, Arc<Mutex<Vec<String>>>) {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let port = listener.local_addr().unwrap().port();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&requests);
        tokio::spawn(async move {
            loop {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut lines = BufReader::new(&mut stream).lines();
                let mut request = String::new();
                while let Ok(Some(line)) = lines.next_line().await {
                    if line.is_empty() {
                        break;
                    }
                    request.push_str(&line);
                    request.push('\n');
                }
                // 其他测试可能只连接端口探测，不发送 HTTP 请求。
                if request.is_empty() {
                    continue;
                }
                let status = {
                    let mut seen = seen.lock().unwrap();
                    seen.push(request);
                    if seen.len() > refusals {
                        "401 Unauthorized"
                    } else {
                        "502 Bad Gateway"
                    }
                };
                let reply =
                    format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                let _ = stream.write_all(reply.as_bytes()).await;
            }
        });
        (port, requests)
    }

    /// 规则集下载完成前核心会断开所有连接，此时不能告诉用户已连接。
    #[tokio::test]
    async fn waits_until_the_core_forwards_connections() {
        let api = MihomoApi::new(19097, "test-secret".into());
        let (port, requests) = mixed_port(2).await;
        let state = api
            .wait_forwarding(port, Duration::from_secs(5), || false)
            .await;
        assert_eq!(state, Forwarding::Ready);
        let requests = requests.lock().unwrap();
        assert_eq!(requests.len(), 3);
        assert!(
            requests[0].starts_with("GET http://127.0.0.1:19097/version HTTP/1.1\n"),
            "{}",
            requests[0]
        );
        // 控制密钥不经过代理端口。
        assert!(!requests[0].contains("test-secret"), "{}", requests[0]);
    }

    #[tokio::test]
    async fn a_slow_rule_set_does_not_block_connecting_forever() {
        let api = MihomoApi::new(19097, String::new());
        let (port, _requests) = mixed_port(usize::MAX).await;
        let state = api
            .wait_forwarding(port, Duration::from_millis(300), || false)
            .await;
        assert_eq!(state, Forwarding::Late);
    }

    #[tokio::test]
    async fn canceling_stops_the_wait() {
        let api = MihomoApi::new(19097, String::new());
        let (port, requests) = mixed_port(usize::MAX).await;
        let seen = Arc::clone(&requests);
        let started = Instant::now();
        let state = api
            .wait_forwarding(port, Duration::from_secs(10), move || {
                seen.lock().unwrap().len() >= 2
            })
            .await;
        assert_eq!(state, Forwarding::Cancelled);
        assert!(started.elapsed() < Duration::from_secs(3));
    }

    /// 流量每秒推送一条，直到核心停止；不能套用普通请求的总时限。
    #[tokio::test]
    async fn traffic_keeps_flowing_past_the_request_timeout() {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let api = MihomoApi {
            timeout: Duration::from_millis(300),
            ..MihomoApi::new(listener.local_addr().unwrap().port(), String::new())
        };
        tokio::spawn(async move {
            loop {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut lines = BufReader::new(&mut stream).lines();
                if lines.next_line().await.ok().flatten().as_deref()
                    != Some("GET /traffic HTTP/1.1")
                {
                    continue;
                }
                stream.write_all(b"HTTP/1.1 200 OK\r\n\r\n").await.unwrap();
                while stream.write_all(b"{\"up\":1,\"down\":2}\n").await.is_ok() {
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
            }
        });
        let (sender, mut receiver) = mpsc::channel(32);
        tokio::spawn(async move { api.stream_traffic(sender).await });
        let started = Instant::now();
        while started.elapsed() < Duration::from_millis(900) {
            assert_eq!(
                receiver.recv().await,
                Some((1, 2)),
                "流量在 {:?} 后中断",
                started.elapsed()
            );
        }
    }

    #[tokio::test]
    async fn ordinary_requests_still_time_out() {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let api = MihomoApi {
            timeout: Duration::from_millis(300),
            ..MihomoApi::new(listener.local_addr().unwrap().port(), String::new())
        };
        let answer = tokio::time::timeout(Duration::from_secs(3), api.version()).await;
        assert!(answer.expect("请求没有时限").is_err());
        drop(listener);
    }

    #[tokio::test]
    async fn connections_carry_source_and_start() {
        let (api, server) = controller(&[(
            "/connections",
            r#"{"connections":[{"id":"1","metadata":{"network":"tcp","type":"HTTPS","sourceIP":"127.0.0.1","sourcePort":"62619","destinationIP":"","destinationPort":"443","host":"set.example.com","process":""},"upload":1,"download":2,"start":"2026-12-25T23:43:02.090214+08:00","chains":["DIRECT","🐟 漏网之鱼"],"rule":"RuleSet","rulePayload":"Inline"}]}"#,
        )])
        .await;
        let connections = api.connections().await.unwrap();
        server.await.unwrap();
        assert_eq!(connections[0].source, "127.0.0.1:62619");
        assert_eq!(connections[0].started, 1_798_213_382_090);
    }

    #[test]
    fn encodes_uri_segment() {
        assert_eq!(
            encode_segment("🚀 代理"),
            "%F0%9F%9A%80%20%E4%BB%A3%E7%90%86"
        );
        assert_eq!(encode_segment("simple-name_1.0~"), "simple-name_1.0~");
    }
}

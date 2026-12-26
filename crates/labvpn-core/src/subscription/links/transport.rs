//! VMess、VLESS、Trojan 共用的传输选项，以及 Hysteria 2 URI。

use super::{decode, endpoint, json, node, percent_decode, Params, Value};

pub(super) fn uri(kind: &str, address: &str, params: &Params) -> Option<Value> {
    let (user, server) = address.rsplit_once('@')?;
    let user = percent_decode(user)?;
    let (host, port) = endpoint(server)?;
    let mut proxy = node(kind, host, port)?;
    if user.is_empty() || user.chars().any(char::is_control) {
        return None;
    }
    if kind == "trojan" {
        proxy["password"] = json!(user);
    } else {
        proxy["uuid"] = json!(user);
        if kind == "vmess" {
            proxy["alterId"] = json!(params.get("aid").unwrap_or("0").parse::<u16>().ok()?);
            proxy["cipher"] = json!(params.get("scy").unwrap_or("auto"));
        } else {
            copy(params, &mut proxy, "flow", "flow");
            copy(params, &mut proxy, "encryption", "encryption");
        }
    }
    transport(&mut proxy, kind, params)?;
    Some(proxy)
}

pub(super) fn vmess(address: &str) -> Option<Value> {
    let data: Value = serde_json::from_str(&decode(&percent_decode(address)?)?).ok()?;
    // v2rayN 的 port 和 aid 既可能是数字，也可能是字符串。
    let mut params = Params::default();
    for (key, value) in data.as_object()? {
        let text = match value {
            Value::String(s) => s.to_owned(),
            Value::Number(_) | Value::Bool(_) => value.to_string(),
            _ => continue,
        };
        let key = match key.as_str() {
            "net" => "type",
            "type" => "headertype",
            "tls" => "security",
            other => other,
        };
        params.0.insert(key.to_ascii_lowercase(), text);
    }
    let mut proxy = node("vmess", params.get("add")?, params.get("port")?)?;
    proxy["uuid"] = json!(params.get("id")?);
    proxy["cipher"] = json!(params.get("scy").unwrap_or("auto"));
    proxy["alterId"] = json!(params.get("aid").unwrap_or("0").parse::<u16>().ok()?);
    copy(&params, &mut proxy, "ps", "name");
    transport(&mut proxy, "vmess", &params)?;
    Some(proxy)
}

fn copy(params: &Params, proxy: &mut Value, key: &str, field: &str) {
    if let Some(value) = params.get(key) {
        proxy[field] = json!(value);
    }
}

fn transport(proxy: &mut Value, kind: &str, params: &Params) -> Option<()> {
    let security = params.get("security").unwrap_or("none");
    let tls = match security {
        "tls" | "reality" | "true" | "1" => true,
        "none" | "false" | "0" => kind == "trojan",
        _ => return None,
    };
    if kind != "trojan" {
        proxy["tls"] = json!(tls);
    }
    let host = params.get("host");
    if tls {
        let sni_key = if kind == "trojan" {
            "sni"
        } else {
            "servername"
        };
        if let Some(sni) = params.get("sni").or(params.get("peer")).or(host) {
            proxy[sni_key] = json!(sni.split(',').next()?);
        }
        if let Some(alpn) = params.get("alpn") {
            proxy["alpn"] = json!(alpn.split(',').map(str::trim).collect::<Vec<_>>());
        }
        copy(params, proxy, "fp", "client-fingerprint");
        if params.flag("allowinsecure") || params.flag("insecure") {
            proxy["skip-cert-verify"] = json!(true);
        }
        if security == "reality" {
            proxy["reality-opts"] = json!({
                "public-key": params.get("pbk")?,
                "short-id": params.get("sid").unwrap_or_default()
            });
            if params.get("fp").is_none() {
                proxy["client-fingerprint"] = json!("chrome");
            }
        }
    }
    let network = params.get("type").unwrap_or("tcp");
    let path = params.get("path").unwrap_or("/");
    match network {
        "tcp" if params.get("headertype") != Some("http") => {}
        "tcp" | "http" => {
            proxy["network"] = json!("http");
            proxy["http-opts"] = json!({"path": [path]});
            if let Some(host) = host {
                proxy["http-opts"]["headers"] = json!({"Host": [host]});
            }
        }
        "ws" | "httpupgrade" => {
            proxy["network"] = json!("ws");
            let mut options = json!({"path":path});
            if let Some(host) = host {
                options["headers"] = json!({"Host":host});
            }
            if network == "httpupgrade" {
                options["v2ray-http-upgrade"] = json!(true);
                options["v2ray-http-upgrade-fast-open"] = json!(true);
            }
            if let Some(ed) = params.get("ed") {
                options["max-early-data"] = json!(ed.parse::<u32>().ok()?);
                options["early-data-header-name"] =
                    json!(params.get("eh").unwrap_or("Sec-WebSocket-Protocol"));
            }
            proxy["ws-opts"] = options;
        }
        "grpc" => {
            proxy["network"] = json!("grpc");
            let service = params
                .get("servicename")
                .or(params.get("path"))
                .unwrap_or_default();
            proxy["grpc-opts"] = json!({"grpc-service-name": service});
        }
        "h2" => {
            proxy["network"] = json!("h2");
            proxy["h2-opts"] = json!({"path":path});
            if let Some(host) = host {
                proxy["h2-opts"]["host"] = json!(host.split(',').collect::<Vec<_>>());
            }
        }
        _ => return None,
    }
    copy(params, proxy, "packetencoding", "packet-encoding");
    Some(())
}

pub(super) fn hysteria(address: &str, params: &Params) -> Option<Value> {
    let address = address.trim_end_matches('/');
    let (password, server) = address.rsplit_once('@').unwrap_or(("", address));
    let (host, ports) = if address.ends_with(']') || !server.contains(':') {
        (server, "443")
    } else {
        endpoint(server)?
    };
    let mut proxy = node("hysteria2", host, ports.split(['-', ',']).next()?)?;
    if ports.contains(['-', ',']) {
        for part in ports.split(',') {
            let (start, end) = part.split_once('-').unwrap_or((part, part));
            let start = start.parse::<u16>().ok()?;
            if start == 0 || start > end.parse::<u16>().ok()? {
                return None;
            }
        }
        proxy["ports"] = json!(ports);
    }
    proxy["password"] = json!(percent_decode(password)?);
    copy(params, &mut proxy, "sni", "sni");
    copy(params, &mut proxy, "pinsha256", "fingerprint");
    if params.flag("insecure") {
        proxy["skip-cert-verify"] = json!(true);
    }
    if let Some(obfs) = params.get("obfs") {
        proxy["obfs"] = json!(obfs);
        proxy["obfs-password"] = json!(params.get("obfs-password")?);
    }
    Some(proxy)
}

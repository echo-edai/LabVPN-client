//! Shadowsocks SIP002、旧版整段 Base64 和 ShadowsocksR。

use super::{decode, endpoint, json, node, percent_decode, split, Params, Value};

pub(super) fn ss(address: &str, query: &Params) -> Option<Value> {
    let decoded;
    let (user, server) = if let Some((user, server)) = address.rsplit_once('@') {
        let user = percent_decode(user)?;
        let credentials = if user.contains(':') {
            user
        } else {
            decode(&user)?
        };
        (credentials, server)
    } else {
        decoded = decode(&percent_decode(address)?)?;
        let (user, server) = decoded.rsplit_once('@')?;
        (user.to_owned(), server)
    };
    let (cipher, password) = user.split_once(':')?;
    if cipher.is_empty() || password.is_empty() {
        return None;
    }
    let (host, port) = endpoint(server)?;
    let mut proxy = node("ss", host, port)?;
    proxy["cipher"] = json!(cipher);
    proxy["password"] = json!(password);
    if let Some(plugin) = query.get("plugin") {
        plugin_options(&mut proxy, plugin)?;
    }
    Some(proxy)
}

fn plugin_options(proxy: &mut Value, text: &str) -> Option<()> {
    let mut parts = text.split(';');
    let plugin = match parts.next()? {
        "obfs" | "simple-obfs" | "obfs-local" => "obfs",
        "v2ray-plugin" => "v2ray-plugin",
        _ => return None,
    };
    let mut options = json!({});
    for part in parts {
        let (key, value) = split(part, '=');
        match key {
            "obfs" | "mode" => options["mode"] = json!(value),
            "obfs-host" | "host" => options["host"] = json!(value),
            "path" => options["path"] = json!(value),
            "tls" | "mux" | "skip-cert-verify" => {
                options[key] = json!(matches!(value, "" | "1" | "true"));
            }
            _ => {}
        }
    }
    if plugin == "v2ray-plugin" && options.get("mode").is_none() {
        options["mode"] = json!("websocket");
    }
    proxy["plugin"] = json!(plugin);
    proxy["plugin-opts"] = options;
    Some(())
}

pub(super) fn ssr(address: &str) -> Option<Value> {
    let decoded = decode(&percent_decode(address)?)?;
    let (address, query) = split(&decoded, '?');
    let params = Params::parse(query)?;
    // 从右侧拆分，兼容 IPv6 地址中的冒号。
    let mut fields = address.trim_end_matches('/').rsplitn(6, ':');
    let password = decode(fields.next()?)?;
    let obfs = fields.next()?.trim_end_matches("_compatible");
    let cipher = fields.next()?;
    let protocol = fields.next()?.trim_end_matches("_compatible");
    let port = fields.next()?;
    let host = fields.next()?;
    if [password.as_str(), obfs, cipher, protocol].contains(&"") {
        return None;
    }
    let mut proxy = node("ssr", host, port)?;
    proxy["cipher"] = json!(if cipher == "none" { "dummy" } else { cipher });
    proxy["password"] = json!(password);
    proxy["protocol"] = json!(protocol);
    proxy["obfs"] = json!(obfs);
    for (key, dest) in [
        ("remarks", "name"),
        ("obfsparam", "obfs-param"),
        ("protoparam", "protocol-param"),
    ] {
        if let Some(value) = params.get(key) {
            proxy[dest] = json!(decode(value)?);
        }
    }
    Some(proxy)
}

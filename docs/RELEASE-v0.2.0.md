# LabVPN v0.2.0

## 核心亮点与变更

### 1. 校园网内核切换为 `AkiraSalvare/fdu-connect`（默认 aTrust 零信任）
- 内置侧车切换至上游 [`AkiraSalvare/fdu-connect`](https://github.com/AkiraSalvare/fdu-connect)（commit `1cc606fb7a7655328a65eae678f9f9b6e22637bf` + 补丁 `scripts/fdu-connect.patch`，构建标识 `-labvpn-a1`），默认启用 **aTrust** 协议（继续兼容旧版 EasyConnect）。
- **原生窗口自动完成复旦统一身份认证**：支持 UIS 密码、微信扫码及多跳 SSO / MFA 二次验证，自动截获网关回调票据并通过本机加密通道持久化会话，有效期内重连无需重复弹窗；支持在设置页查看缓存登录态及一键清除会话重登。
- **支持授信终端达上限在线解绑（`CodeDevice`）与 2FA 交互**：支持短信、TOTP、Radius 与授信设备解绑验证；修复取消弹窗或后端超时过期时模态框无法关闭的死锁以及托盘提前连接错过认证事件的竞态。
- **彻底解决 aTrust 常见登录/断流根因**：
  - 移除已废弃的 4 个旧版 TOML 配置键，解决新版 `fdu-connect` 启动即退且错误日志被吞的问题。
  - 修复数据面中继节点裸 IP 拨号时的 TLS SAN 校验失败（保持网关控制面严格 WebPKI 校验）。
  - 修复过期 `session_key` 导致的永久登录失败死循环（自动清空旧 Cookie 回退交互认证，并在失效时清理缓存）。
  - `aTrust` 模式下启用 `graceful` SOCKS5 宽限应答、设置 `proxy_all = false` 与 `auto_detect_interface = true`，避免非白名单复旦域名触发服务端/客户端 ACL 断流或底层回环。

### 2. 双层无冲突分流与防环路加固
- 保持「`mihomo` 统一承载系统代理 / TUN + Fake-IP 域名还原 → SOCKS5（`127.0.0.1:11080`）透传原始域名至非特权 `fdu-connect`」架构，避免双重 TUN/Fake-IP 网卡冲突与多余提权。
- 将 `vpn.fudan.edu.cn`、`id.fudan.edu.cn`、`uis.fudan.edu.cn`、`stuvpn.fudan.edu.cn` 及动态配置的网关域名全面纳入 `fake-ip-filter`、公共 DNS `nameserver-policy` 与顶层 `DIRECT` 规则，且校外未连通 VPN 时不再将 `+.fudan.edu.cn` 指向不可达的校内 DNS。
- 修复 Windows 平台无活跃 TUN 网卡时未绑定探针导致的校内网络误判（避免在校园网内强行拉起 aTrust 触发网关拦截）。
- 固定 `mixed-port` 入口与复用模式精确 SOCKS5 握手，支持一条受限回环托管端口转发，并完善核心与校园隧道异常时的状态回滚、孤儿 `fdu-connect.pid` / 临时配置清扫及跨层启停时序。

### 3. 特权服务 `labvpn-helper 0.2.0` 与安全合规
- `labvpn-helper` 升级至 `0.2.0`：新增 `SIGTERM`/`SIGINT` 优雅退出回收 `mihomo` 子进程，关键运行时文件启用 `O_NOFOLLOW` 防符号链接覆写及全长安全擦除。
- `secrets.rs` 避免因瞬时 `machine_id` 获取异常重置整个加密密钥库；`open_path` 收紧为受控目录或 `https://github.com` 白名单链接；日志与导出配置/诊断包自动脱敏 EasyConnect `Token:` 与订阅 URL。

### 4. 前端交互、双语与性能体验
- 修正 `t()` 语言切换响应性并实现 `en-US.ts` 与 `zh-CN.ts` 全量键编译期对齐。
- 主连接失败或 VPN 异常时在总览页与卡片直接展示清晰错误详情与直达配置入口，修复实时在线时长、脏表单覆盖及向导跳转死循环，并对审计分析页与日志列表做了记忆化优化。
- 预置 MetaCubeX 全面分流与 AI 服务规则集，支持导入档案实时核验与历史连接出站审计。

---

## 升级与使用提示

- **TUN 模式用户**：升级后请先在主界面断开连接，然后前往「设置 → 特权服务」点击更新随包附带的 `labvpn-helper 0.2.0`。
- **macOS 签名说明**：未配置 Apple Developer ID 公证的构建采用 ad-hoc 签名；若首次打开遇到系统拦截，请在「系统设置 → 隐私与安全性」点击「仍要打开」，或在终端执行 `xattr -cr /Applications/LabVPN.app`。
- **开源许可与源码合规**：本发行版随附 `fdu-connect`（AGPL-3.0，含补丁后完整源码归档 `fdu-connect-source-1cc606fb7a76-labvpn-a1.tar.gz`）与 `mihomo`（GPL-3.0）独立进程及许可证声明文件。

# LabVPN 架构设计

> 配套阅读：`demand.md`（需求）、`AGENT.md`（开发规范）、`docs/RULES.md`（规则模型）。

## 1. 设计目标

| 目标 | 手段 |
|---|---|
| 一套代码跑三平台 | Tauri 2（Rust + WebView）+ 跨平台 sidecar（mihomo / fdu-connect） |
| 分流能力对齐 Clash | 一切流量交给 mihomo 规则引擎，不自己写转发逻辑 |
| 校内免 VPN | 多信号校园网检测 + 代理组热切换（不重启核心） |
| 可扩展 | 纯逻辑核心库、数据驱动规则、平台 trait、helper 协议化 |
| 安全 | 最小特权；TUN 才提权；密钥系统钥匙串/本机加密 |
| 好看 | 统一设计系统 + 深浅色 + 动效，前端零业务逻辑 |

## 2. 总体架构

```
┌──────────────────────────── LabVPN 桌面应用（Tauri 2）────────────────────────────┐
│                                                                                   │
│  React 渲染层 (Vite)                    Rust 应用层 (src-tauri)                     │
│  ┌───────────────┐   Tauri IPC   ┌───────────────────────────────────────────┐    │
│  │ pages/ 向导 3+1 │ ───────────> │ commands/  (薄命令层)                      │    │
│  │ stores (Zustand)│ <─────────── │ services/  配置编排 / 引擎 / VPN / 订阅 /  │    │
│  │ components/ UI  │   事件/状态   │            检测 / SSH / 系统代理 / 日志    │    │
│  └───────────────┘               └───────┬───────────────┬───────────────────┘    │
│                                          │               │                        │
│                                  ┌───────▼──────┐ ┌──────▼─────────┐              │
│                                  │ labvpn-core  │ │ platform trait │              │
│                                  │ 纯逻辑库      │ │ (mac/win/linux)│              │
│                                  └──────────────┘ └──────┬─────────┘              │
└──────────────────────────────────────────────────────────┼────────────────────────┘
                    │ 子进程(用户态)                       │ helper IPC (仅 TUN 模式)
          ┌─────────▼─────────┐  ┌──────────▼──────┐  ┌──▼──────────────┐
          │ mihomo（核心）     │  │ fdu-connect     │  │ labvpn-helper   │
          │ TUN / 混合代理端口 │  │ 校内 VPN(SOCKS) │  │ (root/admin)    │
          │ REST 控制 API     │  │ 11080           │  │ 托管 mihomo+TUN │
          └─────────┬─────────┘  └──────────┬──────┘  └─────────────────┘
                    │                       │
                    └──────── 10/8 → FDU ───┘
                             其余 → 订阅节点 / 直连 / SSH
```

**职责边界**

- mihomo：唯一流量入口与规则决策者（TUN 或系统代理），提供 REST API（代理组、延迟、流量、连接）。
- fdu-connect：只暴露 SOCKS5（默认 `127.0.0.1:11080`），由 mihomo 作为 `socks5` outbound 使用；自身不做全局路由。
- labvpn-helper：只在 TUN 模式使用，root 身份启动并守护 mihomo；不做任何业务决策。
- Rust 应用层：配置真相源、生成 mihomo 配置、编排生命周期、系统集成。
- React：只渲染与交互，不拼配置。

混合代理端口是固定入口，可同时接受 HTTP 和 SOCKS5。内部控制端口冲突时可以自动避让。校内 SOCKS5 是独立出站端口，即使因处于校内暂未连接，也不会分配给控制接口。托管模式不接管已有监听器。复用模式先连接配置的回环地址，再做无认证 SOCKS5 握手，也支持监听所有地址的外部服务。连接被拒绝，或连接超时且回环端口可以绑定时，才提示没有程序监听。握手结果不用于推断进程归属或远端可达性。

可选的单条校内端口转发由托管的 fdu-connect 提供，不是 `school` SOCKS5 出站的前置条件。LabVPN 校验回环监听地址、IPv4 目标和端口隔离，按 TCP/UDP 检查绑定后才登录。`[[port_forwarding]]` 位于 TOML 末尾，避免将根级的 DNS 和域名配置读入转发表。托管启动检查 SOCKS5 和转发监听，登录测试只使用临时 SOCKS5。

## 3. 进程模型与两种运行模式

| 模式 | 谁运行 mihomo | 权限 | 能力 | 默认 |
|---|---|---|---|---|
| **系统代理模式**（user） | GUI 子进程 | 用户态 | HTTP/SOCKS 代理生效；非代理应用（裸 TCP/IP）不接管 | 回退 |
| **TUN 模式**（helper） | helper 子进程 | root/admin | 全流量接管：`10.0.0.0/8`、任意 TCP/UDP、SSH | 首选（一次提权） |

- macOS 和 Linux 可一次安装由 launchd 或 systemd 托管的 helper。Windows 通过 UAC 按需启动，断开后退出。直接重新连接时可保留响应正常的 helper。
- helper 不可用或用户拒绝提权 → 自动降级系统代理，并在 UI 明确提示"当前模式下裸 IP 流量不走分流"。
- 模式切换不丢配置：同一份 `mihomo.yaml`，TUN 相关字段由生成器按模式裁剪。

离线测速使用独立的用户态 mihomo，工作目录为 `node-test/`。它没有代理入口，不申请提权，也不改系统代理。详见 §6.2。

## 4. 数据流

### 4.1 配置 → 生效

```
用户编辑(前端表单)
  → invoke("save_config", AppConfig)            # 校验 + 持久化（secrets 另存）
  → AppState::save_config_with_secrets()
  → services::orchestrator::apply_config()      # 已连接时执行
       1. 停止测速，恢复系统代理，停止运行中的核心
       2. 比较两校登录参数，核验本地握手，按需登录
       3. rules::build() + generator::generate()  # 生成分流规则和 YAML
       4. GUI 或 helper 启动核心并验证监听器
       5. 热切换校内组和订阅出口，按需接管系统代理
```

### 4.2 流量路径（离校，TUN 模式）

```
应用 → TUN(mihomo) → 规则匹配
  ├─ 10.0.0.0/8 / *.fudan.edu.cn → 🎓 校内 → 校内 VPN(socks5 11080) → 校园内网
  ├─ SSH 绑定域名/CIDR          → 🐧 SSH   → ssh outbound（公网服务器）
  ├─ CN 域名/IP                 → DIRECT
  ├─ 广告域名                    → REJECT
  └─ 其他                       → 🚀 代理 → proxy-provider(订阅) → 机场
```

### 4.3 流量路径（校内）

校园网检测命中且启用「校内自动跳过 VPN」→ 不启动 fdu-connect → `🎓 校内` 组切到 `DIRECT` → 校内流量走本地网络，其余规则不变。离校时先热切换校内组，再恢复 VPN 连接，后台登录期间不会沿用旧的直连选择。

### 4.4 校园网检测

`labvpn-core/src/probe.rs` + `apps/desktop/src-tauri/src/services/campus.rs`

信号（投票 + 置信度）：

| 信号 | 说明 | 权重 |
|---|---|---|
| 内网 TCP 探针 | 绑定物理网卡直连 `10.176.52.2:443`、`202.120.224.26:53(UDP)`、`10.203.8.198:443` | 高 |
| 本地 IP 段 | 物理网卡地址命中 `10.188.0.0/16`、`202.120.0.0/16`、`2001:da8:8001::/48` | 高 |
| Wi-Fi SSID | `fduwireless*`、`FudanUniversity`、`eduroam`（尽力而为） | 中 |
| 默认路由特征 | 网关/接口提示（辅助诊断） | 低 |

关键实现：**探针绑定物理接口**，不把 `utun` 等虚拟默认网卡当作校园网网卡。未成功绑定的探针即使可达，也只显示为诊断信息，不计入校内评分：

- macOS：`setsockopt(IPPROTO_IP, IP_BOUND_IF, ifindex)`（免提权）
- Windows：当前探针未实现绑卡，自动判定依赖本地 IP 段和 Wi-Fi SSID，可手动覆盖。
- Linux：尝试按接口索引绑定；平台或权限不允许时仅使用 IP 段/SSID 信号。

结果结构：`CampusStatus { on_campus, confidence, signals[], checked_at, manual_override }`。
状态机每 60s 或网络变更（接口 up/down、默认路由变化）时重检；`manual_override` 优先。

### 4.5 校内 VPN 默认路由（fdu-connect `proxy_all`）

fdu-connect 的 SOCKS 出口默认按“RVPN 域名/网段规则”决定走隧道还是直连：未被规则收录的目标
（典型是解析到公网 CDN 的域名，如旦挞的 `static.fduhole.com`）会被它判为直连。该连接随后又被
mihomo TUN 抓回，并按 `nameserver-policy` 用校内 DNS 解析（离校不可达），最终请求反复失败。

因此 LabVPN 生成的 `config.toml` 默认写入 **`proxy_all = true`**（「校内 VPN → 高级 → 校园 VPN 默认路由」可关闭）：

- 凡交给 `🏫 校内 VPN` 的流量一律由 RVPN 隧道承载，不再出现“VPN 内部再直连”的半程路由；
- 与 mihomo 分流不冲突：进入 fdu-connect 的流量本来就只来自 `10/8`、复旦域名与“额外走校内的域名”规则。

### 4.6 慢握手宽限（`robust-socks` 补丁）

RVPN 的 TCP 握手在 fdu-connect 的用户态 gVisor 栈中完成，路径短时丢包时 `gonet.DialTCP`
会退避重传且**没有超时、不可取消**；而 mihomo 对 SOCKS5 拨号只等 5s，于是「慢但能成功」的
连接被记为 `context deadline exceeded`，并在 fdu-connect 侧留下半开连接与泄漏 goroutine。

捆绑的 fdu-connect（见 [`scripts/fdu-connect.patch`](../scripts/fdu-connect.patch)）修复：

1. `stack.Stack.DialTCPContext` + `gonet.DialContextTCP`：握手可被上下文取消；
2. SOCKS5 宽限应答 + 分段重试：2s（`socks_early_reply_ms`）内完成的连接保持严格 SOCKS5；
   超过则先回成功，每 4s 一次握手、失败即换新连接（新源端口/新 NAT 表项）重试，总预算
   20s（`socks_connect_timeout`），期间 `Read/Write` 阻塞等待；gVisor 的 `TCPMinRTO`
   同时从 1s 降到 500ms；
3. 这两个值由 `services/vpn.rs` 写入生成的 `config.toml`。

### 4.7 aTrust 浏览器登录

`services/vpn_auth.rs` + `services/login_window.rs` + `platform/webview2.rs`。主程序与托管的 fdu-connect 通过标准输入输出逐行通信：

1. fdu-connect 输出 `LABVPN_AUTH {kind, loginUrl}`，主程序打开隐身登录窗口。窗口只能访问网关、登录页、两者所属学校的其他站点，以及微信 / 企业微信 / QQ 登录页。
2. 认证完成后网关跳转到带一次性授权码的回调地址。授权码**只能兑换一次**，窗口不能访问它：主程序截留地址，写入 fdu-connect 的标准输入，由它兑换。
3. WebView2 处理服务器重定向时，取消导航之前请求可能已经发出，授权码随之作废。Windows 因此先打开空白页，装好页面请求拦截再加载登录页；命中回调的请求在本机应答 204。
4. 登录成功后 fdu-connect 输出 `LABVPN_SESSION`（会话，加密存本机，有效期内重连不弹窗）和 `LABVPN_ROUTES`（当前账号可用的域名与网段，生成 `CampusGateway` 规则，见 [RULES §3.1](RULES.md#31-按学校调整的校内规则)）。

这三类输出的内容都不写入日志。第 3 步由 `tests/login_window.rs` 在 Windows CI 上用真实 WebView2 验证。

### 4.8 MotionPro 账号密码登录（同济）

同济面向师生的 VPN 是 Array Networks 的 SSL VPN，官方客户端叫 MotionPro。协议在 fdu-connect 补丁的 `client/motionpro` 中实现，隧道建立后与其他协议共用用户态网络栈和 SOCKS5 出口。同济的 aTrust 网关只接受另外开通的账号，仅作备用。

1. **密码只发给证书匹配的网关。** 部分境外 DNS 给出的地址没有登录页，证书也不匹配；这时改连内置的已知地址，证书仍按域名校验。
2. **标准输入一直保持打开。** 主程序关闭它（断开、退出、崩溃或被强制结束）时，fdu-connect 先在网关注销会话再退出，不占用账号的在线名额。
3. **短暂断网由 fdu-connect 恢复**：用原会话重建隧道，不重新提交密码。
4. **结束原因**：登录失败输出 `VPN client setup error:`，会话被网关结束输出 `VPN session ended:`。`services/vpn_ending.rs` 据此给出说明，并判断能否自动重试。密码被拒绝或在别处登录而下线时，`SignInHold` 记住这组账号密码，自动流程不再提交，直到用户主动连接或修改密码。
5. **掉线立即生效**：连接程序退出会唤醒监控任务，不等 15 秒一次的检查；校内分组随即改为直连，重新连接后恢复。
6. 网关下发全量路由时，主程序只从中提取学校域名和私网网段。同济另有一条内置的 `100.64.128.0/17` 规则，优先于 LAN 直连。见 [RULES §3.1](RULES.md#31-按学校调整的校内规则)。

VPN 监控、代理核心看门狗与用户操作共用一把连接锁。两个后台检查的间隔相同，因此会等对方做完，最多 5 秒；锁被更长的操作占用时跳过本轮。

### 4.9 双校连接

`campusVpn` 保持单校配置格式，双校开启后作为复旦连接。`tongjiVpn` 默认关闭，仅保存启用状态、托管方式、账号、回环端口和额外域名。托管时固定使用同济 MotionPro 网关，并通过原有的按网关隔离的密钥引用读取密码。不会复制复旦会话、密码、转发、探测目标或自定义可执行文件。

桌面进程为每校持有一个 `VpnManager`。托管模式的 PID 和临时配置分别写入 `vpn/` 和 `vpn/tongji/`。连接事务由同一把锁串行编排，先保留或启动复旦连接，再准备同济连接。退出、取消和失败回滚覆盖两个管理器。一个 mihomo 进程负责全部分流，TUN 与系统代理各只有一个管理者，helper 协议和权限不变。

两校的状态事件分别为 `vpn://status` 和 `vpn://tongji`。托管退出立即通知监控，复用模式每 15 秒检查一次本机 SOCKS5 握手。失效时将对应组切到 `REJECT`，恢复连接后切回本校。复旦校内跳过使用 `DIRECT`，不会停用同济。aTrust 和 MotionPro 只检查本机握手，连续 3 次失败时复查并按需重启托管进程，30 分钟内最多 3 次。托管登录被拒绝时保留人工处理流程，避免反复提交密码。

## 5. 配置模型（`labvpn-core/src/config.rs`）

```rust
AppConfig {
  version: u32,
  subscription: SubscriptionConfig { url?, name, update_interval_hours, user_agent, use_remote_provider },
  campus_vpn: CampusVpnConfig { enabled, username, password_ref, server, port, totp_secret_ref?,
                                socks_port, binary_path?, auto_detect, skip_when_on_campus,
                                probe_targets[], campus_cidrs[], extra_vpn_args[] },
  ssh_proxy: SshProxyConfig { enabled, host, port, username, auth: Password{ref}|Key{path, passphrase_ref},
                              routes: Vec<SshRoute{ kind: Domain|Cidr, value }> },
  routing: RoutingConfig { mode: Smart|Minimal|Strict|Global|Direct, custom_rules: Vec<String>,
                           adblock: bool, dns: DnsConfig, group_overrides },
  engine: EngineConfig { mixed_port, controller_port, controller_secret_ref, tun: bool, stack, mtu,
                        allow_lan, ipv6, system_proxy: bool, auto_start: bool, log_level },
  ui: UiConfig { theme, language, tray, auto_launch },
}
```

- 敏感字段只存 **引用**（`password_ref` 等），真实值在 `services/secrets.rs`。
- 配置落盘：`app_data/config.json`；生成物：`app_data/core/config.yaml`；订阅缓存：`app_data/profiles/`；日志：`app_data/logs/`。
- 版本迁移：`config::migrate(from_version)`，旧字段保留默认值，禁止静默丢数据。

## 6. mihomo 配置生成管线（`labvpn-core/src/generator.rs`）

输入：`AppConfig` + `RuntimeContext { on_campus, vpn_running, ssh_ready, resolved_paths }`
输出：`GeneratedConfig { yaml, warnings, sections }`

生成顺序（固定，便于快照测试）：

1. **基础**：`mixed-port`、`allow-lan`、`mode: rule`、`log-level`、`external-controller`、`secret`、`ipv6`
2. **DNS**：fake-ip、`nameserver`、`proxy-server-nameserver`、`nameserver-policy`（校内域名 → 校内 DNS）、`fake-ip-filter`
3. **TUN**（仅 TUN 模式）：`stack`、`auto-route`、`auto-detect-interface`、`dns-hijack`、`route-exclude-address`（VPN 服务器 IP）
4. **proxies**：`🏫 FDU-RVPN`（socks5）、`🖥 SSH-*`（ssh outbound）、内置 `DIRECT/REJECT` 引用说明
5. **proxy-providers** 使用 HTTP 或本地文件加载订阅。分享链接由应用转换为本地文件。
6. **proxy-groups**：见 `docs/RULES.md` 的拓扑常量
7. **rule-providers**：内置（resource 文件）+ 遥测（远程 CN/geosite，可关）
8. **rules**：由 `rules::build()` 生成的最终有序列表
9. **sniffer / profile / geodata**：域名还原、缓存、geo 文件路径
10. **warnings**：订阅缺失、SSH 未配置、端口冲突等，回传前端展示

> mihomo 的 `-t` 测试模式用于 CI 与"应用前校验"，永远不要生成后不校验就重启核心。

### 6.1 分享链接和订阅缓存

`labvpn_core::subscription::prepare` 识别 Clash YAML、逐行分享链接和 Base64 订阅。原生 YAML 沿用原文。分享链接按协议解析并生成 `proxies`，用 `x-labvpn-links` 记录原格式与跳过的条数。重复名称和内置出口同名时依次加上 `-01`、`-02` 等后缀。

桌面端先拉取并解析，再串行写入独立档案和当前 `profiles/profile.yaml`。文件以私有权限原子替换，配置写入失败时恢复原缓存。所有分享链接都用本地 provider。核心读取 `providers/sub.yaml`，手动选择器读取同一份转换结果中的全部节点，界面摘要只预览前 200 个名称。

### 6.2 节点列表、测速与选择

`subscription::Catalog` 按原顺序提取名称和协议。只将以剩余流量、套餐到期、到期时间、过期时间、距离下次重置、官网、Traffic、Expire 或 Expires 开头的名称列入 `notices`。英文关键词忽略大小写，后面不能紧跟英文字母。若全部命中，仍按节点处理。远程订阅含公告时保留 HTTP provider 和更新间隔，由同一份关键词生成 `exclude-filter`。需要剔除空名或给重名、保留名加后缀时使用本地 provider。本地 provider 只写入处理过的代理项，原始订阅缓存保留公告。

- `get_subscription_nodes` 只读当前订阅及本机结果。节点页读取完整列表，预览的 200 项限制不影响测速。自动模式的 `current` 取自动组实际出口，未连接时为空。
- `test_subscription_nodes(names?)` 默认测全部，指定名称时按当前订阅顺序去重并忽略未知名称。只允许一个批次，重复请求返回 `nodes` 错误。沿用配置中的测速地址，最多并发 12 个，每项 5 秒，测量阶段最多 120 秒。每完成一项发出 `nodes://delay`，携带 `subscriptionId`、`node`、`done`、`total`。只有 `ok` 有毫秒延迟，时间用 RFC 3339。
- 已连接时优先调用 `/providers/proxies/sub/{name}/healthcheck`。离线时优先调用 `/proxies/{name}/delay`，名称按单个路径段编码。离线配置只提取代理项，关闭 TUN 和混合端口，随机生成回环控制端口和密钥。非纯回环订阅启用内部 DNS，使用 `redir-host` 和正式连接相同的引导、默认及节点域名解析服务器，不设置 DNS 监听地址。纯回环节点关闭 DNS。能识别物理出口时指定网卡。就绪后删除配置，收尾时退出并清除工作目录。
- `cancel_node_test` 等待任务结束。取消保留已完成结果，未完成项恢复上次状态。结果按订阅档案存入 `profiles/<id>.delays.json`，按名称合并。切换或刷新先取消旧批次，移除消失的节点，固定节点失效时回到自动模式。
- `select_node(name)` 和 `select_node_auto` 在运行时热切换总出口，并保存选择。即使从手动模式启动，生成器也保留自动组。未连接时只保存选择。

## 7. 生命周期与状态机

```
                ┌──────────────┐
   启动/手动 ──> │   Idle       │
                └──────┬───────┘
   配置合法且用户连接  │ start()
                ┌──────▼───────┐   detect campus → on_campus && skip
                │  Detecting   │───────────────┐
                └──────┬───────┘               │
                       │ off-campus            │ on-campus
                ┌──────▼───────┐        ┌──────▼───────┐
                │ VPNDialing   │        │ DirectOnly   │
                └──────┬───────┘        └──────┬───────┘
                       │ 就绪                   │
                ┌──────▼───────────────────────▼────┐
                │            Running                 │  ← 组热切换、订阅更新、健康检查
                └──────┬───────────────┬─────────────┘
                       │ 用户停止       │ 核心崩溃
                ┌──────▼───────┐ ┌─────▼────────┐
                │  Stopping    │ │ Restarting   │ (指数退避 1s/2s/4s/... max 30s)
                └──────────────┘ └──────────────┘
```

状态事件包括 `engine://status`、`traffic://update`、`campus://status`、`vpn://status`、`vpn://tongji` 和 `nodes://delay`。校内失败原因只进入对应学校的 `VpnStatus`。仅 `state = error` 时返回 `errorKind`，取值见[故障排查](TROUBLESHOOTING.md#3-校内-vpn-登录失败)。

### 7.1 连接事务与回收

主窗口和托盘共用连接事务。断开、重新连接和正常退出先通过 `watch` 递增取消代次，唤醒端口准备、校园检测、订阅下载、域名解析、helper 和核心就绪等等待，通知两校登录及测速，再等待连接锁。已经发起的 Windows UAC 要等授权窗口返回，才能登记和回收提权句柄。测速登记按连接锁、订阅锁、测速锁的顺序进行。登记后只持有测速锁，收尾无需反向申请其他锁。订阅更新在释放订阅锁后才申请重载。

| 操作 | 处理 |
|---|---|
| 应用设置 | 重建核心。两校各自在 `VpnManager::start` 复查 SOCKS5 握手。配置及凭据未变且握手正常时保留进程。握手失败时回收该托管进程，在本次调用内重新登录。 |
| 断开或退出 | 等待测速和登录测试结束，恢复系统代理租约，停止核心及两校连接，核实进程和端口，关闭按需 helper。MotionPro 先关闭输入管道通知注销，最多等 3 秒才强制结束。 |
| 重新连接 | 在同一把锁内先完整断开再连接。启用 TUN 的 Windows 可以保留可用的提权 helper，重新启动其核心。 |
| 启动恢复 | 清理两校、登录测试、核心和测速目录的进程登记与临时文件，恢复代理租约，通知已运行的 helper 停止核心，等待用户连接。 |

只操作持有的子进程句柄或经核验的 PID。桌面端登记 PID、可执行文件绝对路径和监听器，兼容旧的数字 PID。恢复时 `crates/sidecar.rs` 核对系统报告的映像、完整启动参数及本机工作目录。无关进程、仅名称相同的进程和外部复用监听器均不接管。Windows 使用带 `KILL_ON_JOB_CLOSE` 的匿名 Job Object 管理 GUI 和 helper 各自的子进程。Linux 依靠正常清理和下次启动恢复，避免将退出信号绑定到短寿命的工作线程。

只有确认属于本程序且重试后仍存活的进程才会导致 `code = cleanup`，在 `detail` 提供进程、PID 和端口。无权访问的 PID 和僵尸进程直接丢弃登记。读取身份失败时最多重试约 0.5 秒，仍无法确认则记录警告并丢弃登记。进程退出后等端口释放最多 2 秒，超时只记录端口，不保留 PID。Windows Job 分配失败时记录警告，继续使用进程登记。上次清理失败后点连接会先重新恢复。退出清理的总时限为 15 秒，超时留待下次启动恢复。

托管校内端口冲突时跳过本程序仍持有的监听器，按原端口后的 50 个端口依次尝试，均不可用时由系统分配空闲端口。先保存再生成配置。`repair_ports` 以相同方式检查混合端口、控制端口和启用的托管校内端口，不改外部服务端口，不自动连接。端口调整、复用和常规路由说明只写日志。连接结果和状态事件的 `warnings` 只提示影响使用的情况，校内登录失败仍通过各校状态展示。

## 8. 特权 helper 设计（`crates/labvpn-helper`）

**目标**：以 root/admin 运行 mihomo（TUN 必需），其余一切仍在用户态。

- 二进制：`labvpn-helper`（与主应用一同打包，安装时复制到系统目录）
- 通信：回环 TCP `127.0.0.1:38471` + 令牌（`app_data/helper.token`，0600），JSON Lines 协议
- 协议版本 2：App 和 helper 必须同步升级；旧 helper 不具备就绪确认能力，拒绝用于 TUN，明确回退并提示更新。
- 命令集（白名单）：
  | 命令 | 参数 | 说明 |
  |---|---|---|
  | `ping` | - | 存活与版本 |
  | `start_core` | `config_yaml: string, assets: map<path,content>` | 写入工作目录（内置规则 + 附加资源）后启动 mihomo |
  | `confirm_core_ready` | `pid: u32, generation: u64` | App 验证认证控制接口和混合端口后，确认当前会话可清理临时配置 |
  | `stop_core` | - | 停止并等待退出 |
  | `restart_core` | `config_yaml: string` | 先停后起 |
  | `status` | - | 核心 PID、运行时长、最近错误 |
  | `shutdown` | - | 卸载/退出 helper |
- 敏感配置生命周期：每个会话使用 `config-<generation>.yaml`，不再用固定 2.5 秒计时器删除。仅当前 PID 和 generation 匹配的确认可删除当前会话文件；启动失败、停止、子进程退出及 helper 下次启动也清理配置。App 在确认前退出时，文件以 0600 保留至停止或下一次启动；目前尚无独立的确认超时回收机制。
- 连接事务：连接、断开、应用配置、校园切换、独立 VPN 操作和健康恢复共用异步锁。应用配置会重建 mihomo。校内 VPN 在启动参数或凭据变化、旧连接失去响应时重新登录。重建核心仍会中断经由它的现有 TCP/SSH 会话。
- 安全约束：
  - 只接受回环连接；令牌恒定时间比较；
  - 可执行文件固定为 helper 同目录的 `mihomo`（由安装时确定），请求无法指定路径；
  - 配置内容大小上限（如 8MB）、超时、错误不泄露路径以外信息；
  - 运行期不监听除回环外的端口；退出时确保子进程被回收。
- **TUN 自动路由自愈**（macOS，`crates/labvpn-helper/src/tun_guard.rs`）：
  mihomo 的 `auto-route` 偶发丢失下半区自动路由 `1.0.0.0/8 … 64.0.0.0/2`（实测 2026-10-27：
  核心未重启，但 `10.0.0.0/8` 落回默认网关，`ssh 10.x` 超时）。helper 从生成配置的
  `tun.route-exclude-address` 推导本会话应有的路由集合（两个默认半区扣除排除地址，
  并跳过保留网段 `0.0.0.0/8`，与 sing-tun 安装结果一致），每 3 秒校验一次路由表，
  缺失即用 `/sbin/route add` 补回，并把结果写入 `helper.log`。**禁止**补 `0.0.0.0/1`
  （实测手动添加会让 mihomo 所有出口连接 `network is unreachable`，等于断网）。
  Windows / Linux 暂不启用（路由安装方式不同，交给核心自身管理）。
- 安装方式：
  | 平台 | 安装 | 降级 |
  |---|---|---|
  | macOS | `/Library/LaunchDaemons/app.labvpn.helper.plist` + `launchctl bootstrap system` | `osascript … with administrator privileges` 临时启动 |
  | Linux | `/etc/systemd/system/labvpn-helper.service` + `systemctl enable --now` | `pkexec`/`sudo` 临时启动 |
  | Windows | 无服务（避免 SCM 复杂度）：按需以 UAC 启动 helper 进程 | 系统代理模式 |
- **Windows 按需启动**（`services/helper.rs` + `platform/elevation.rs`）：
  - 触发：TUN 已开启、helper 未运行、且连接由用户发起时请求授权；「设置 → 特权服务」也可手动启动或停止。后台自动恢复只使用已在运行的 helper，不弹窗。
  - 启动：`ShellExecuteExW` 的 `runas` 运行随包附带的 `labvpn-helper serve … --parent-pid <主程序进程号>`。参数按 C 运行时规则加引号，安装目录和用户名可以含空格或中文。
  - 就绪：等到版本与协议都和主程序一致。同版本已在运行时直接使用，旧版本先停止并释放端口。进程提前退出时，从 `helper.log` 读取本次写入的错误，不等超时。
  - 降级：用户拒绝或启动失败时回退系统代理，并在连接结果中给出原因。
  - 清理时先用本机令牌发起 `ping`，只向认证成功且符合协议的 helper 发送停止命令。无响应、认证失败或端口被保留时只记录警告。临时 helper 收到 `shutdown` 后退出，Windows 另核实持有的提权进程句柄。helper 按接收连接的顺序核对启停请求，丢弃晚于断开才处理的旧启动请求。崩溃或被安装程序结束时，helper 等到主程序进程消失，停止核心后退出。标准用户借用其他管理员账号授权时，helper 可能无权等待主程序，此时只依赖 `shutdown`。
  - `helper install` 在 Windows 上返回错误。旧版返回成功却什么也没做，主程序随后一直等不到响应。

## 9. 平台差异矩阵

| 能力 | macOS | Windows | Linux |
|---|---|---|---|
| 系统代理 | `networksetup -setwebproxy/-setsocksfirewallproxy` | WinINet 注册表 + `InternetSetOption` 通知 | GNOME `gsettings`（KDE 暂不支持，提示手动） |
| 探测绑卡 | `IP_BOUND_IF` | `IP_UNICAST_IF` | `SO_BINDTODEVICE`（root）→ 源 IP 回退 |
| 自启 | LaunchAgent（`tauri-plugin-autostart`） | 注册表 Run / 启动项 | `~/.config/autostart` |
| 服务日志 | `log show`/文件 | 文件 | `journalctl -u labvpn-helper` |
| 应用数据 | `~/Library/Application Support/app.labvpn.desktop` | `%APPDATA%\app.labvpn.desktop` | `~/.local/share/app.labvpn.desktop` |
| 进程名规则 | `PROCESS-NAME,fdu-connect` | `PROCESS-NAME,fdu-connect.exe` | `PROCESS-NAME,fdu-connect` |

## 10. 安全模型

1. 秘密：`services/secrets.rs` → `SecretStore` trait
   - `KeychainStore`（macOS Keychain / Windows Credential Manager / Linux Secret Service，尽力而为）
   - `EncryptedFileStore`（AES-256-GCM，密钥 = HKDF/SHA256(machine-id + 随机盐)，文件 0600）
2. 渲染进程零文件系统权限：只在 `capabilities/default.json` 开最小命令集合（自定义命令 + 必要插件）。
3. 子进程：路径白名单（应用自带或用户显式选择的二进制）、参数数组、超时、环境变量最小化。
4. 日志脱敏：订阅 URL token、密码、私钥内容统一 `***`。
5. 更新：sidecar 通过 SHA256 校验（`scripts/fetch-sidecars.mjs` 内置校验和）；helper 由主包签名信任链保护。

## 11. 关键扩展点

| 扩展点 | 位置 | 方式 |
|---|---|---|
| 规则预设 | `crates/labvpn-core/src/rules/` | 新增 `RulePreset` 实现 + 数据文件 |
| 订阅格式 | `crates/labvpn-core/src/subscription/` | 通过 `prepare` 识别格式，协议解析放在 `links/` |
| 新出口协议 | mihomo 原生支持优先；`generator/proxies.rs` 映射 | 不改流量路径 |
| 新平台 | `platform/` | 实现 `PlatformService` trait |
| 新提权操作 | `docs/ARCHITECTURE.md` §8 协议 | helper + 客户端 + 测试先行 |
| UI 主题 | `apps/desktop/src/styles/tokens.css` | 只改 token |

## 12. 可观测性

登录、清理、测速的步骤日志记录阶段、轮次、PID、端口和进度，不写入认证输入、会话值、订阅地址或节点服务器地址。fdu-connect 原始行经过凭据和会话脱敏后进入应用日志及登录诊断。mihomo 的应用日志保留拨号结果、节点、命中规则和系统错误，URL 只保留协议和主机。helper 将核心标准输出与错误直接追加至本机 `core.log`，应用读取时才处理 URL。原始文件可能含敏感内容，分享前需要单独检查。

- 结构化日志：`tracing`/`log` 分级，滚动文件（≤5MB×3），UI 日志页可过滤/导出。
- 健康检查：核心 `GET /version`、组延迟、fdu-connect 端口探测、订阅刷新结果。
- 诊断包：一键导出「配置（脱敏）+ 日志 + 环境信息（网卡/路由/端口）」，便于排障。

## 网络分析（stats）

- 后台采样任务（`services/stats.rs`）：每 5 秒读取 mihomo `/connections`，按代理链分类增量流量；
  定时通过公网回显服务探测直连/代理出口 IP；识别 AI 平台域名时记录「平台 → 节点 → 出口 IP」。
- 数据仅写本机 `stats/*.jsonl`（按天滚动，保留天数可配置），命令 `get_analytics` / `get_ai_exposure`
  负责聚合返回给「网络看板」。
- 不含任何远端上报；AI 平台 IP 记录代表「该平台连接发生时实际暴露的出口 IP」。

## macOS Network Extension（规划中）

目标：在「系统设置 → VPN」中显示并控制 LabVPN（对齐 Shadowrocket 体验）。

- **为什么必须 NE**：系统 VPN 列表只接受 `NEPacketTunnelProvider` 扩展；utun（helper 模式）不会显示。
  macOS 无公开 CLI/plist 可创建 VPN 服务（`networksetup` 无 VPN 类型，`scutil --nc` 只能管理已有配置）。
- **前置**：Apple Developer Program、`com.apple.developer.networking.networkextension`
  （packet-tunnel-provider）entitlement、Developer ID 签名 + 公证（如做 System Extension 还需 system-extension 权限）。
- **方案 A（轻量）**：主 App 用 `NETunnelProviderManager` 创建配置；扩展只做开关/状态同步，
  实际分流仍由 helper 的 mihomo TUN 完成（PoC 快，需处理双 utun 路由与 entitlement 审核风险）。
- **方案 B（完整）**：扩展内 `NEPacketTunnelProvider` 接管 packetFlow，转发给 mihomo / 内置代理核心
  （合规性最好，需重构 App ↔ NE ↔ 核心 IPC，预计 1–3 周）。
- **跟踪**：GitHub issue #7。

## v0.1.20 生命周期与代理租约

启动恢复、用户操作和自动恢复共享连接事务锁。启动不连接，`startup_ready` 标记恢复完成；`connection_requested` 独立保存用户意图，核心进程异常退出不会误清空恢复窗口，退出则先清除此意图。

`services/proxy_lease.rs` 在接管前以 0600 原子保存各平台原值。恢复逐字段比较本次写入值，只改回仍匹配的字段，保留外部修改；失败项继续落盘。平台层负责捕获/读取/写入，命令层暴露环境检查和有限的一键操作。安全边界与异常终止限制见 RELEASE-v0.1.20.md。

## v0.1.21 异常恢复与系统状态

配置信封中的 ui.autoLaunch 来自实际登录项；配置持久化字段仅保留兼容。启动恢复独立为 services/startup.rs，在连接锁内运行，失败保存原因并阻止连接。“安全断开并恢复”可重试；helper StopCore 必须在 10 秒内返回显式 stopped 状态。卸载或临时启动 helper 同样串行并要求已断开。

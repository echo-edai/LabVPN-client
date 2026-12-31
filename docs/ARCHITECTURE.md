# LabVPN 架构设计

> 配套阅读：`demand.md`（需求）、`AGENT.md`（开发规范）、`docs/RULES.md`（规则模型）。

## 1. 设计目标

| 目标 | 手段 |
|---|---|
| 一套代码跑三平台 | Tauri 2（Rust + WebView）+ 跨平台 sidecar（mihomo / fdu-connect） |
| 分流能力对齐 Clash | 一切流量交给 mihomo 规则引擎，不自己写转发逻辑 |
| 校内免 VPN | 多信号校园网检测，按需切换代理组或重建核心 |
| 可扩展 | 纯逻辑核心库、数据驱动规则、平台模块、helper 协议 |
| 安全 | TUN 核心由提权 helper 运行，凭据在本机加密保存 |
| 好看 | 统一设计变量、深浅色、动效和西瓜大王插画 |

## 2. 总体架构

```
┌──────────────────────────── LabVPN 桌面应用（Tauri 2）────────────────────────────┐
│                                                                                   │
│  React 渲染层 (Vite)                    Rust 应用层 (src-tauri)                     │
│  ┌───────────────┐   Tauri IPC   ┌───────────────────────────────────────────┐    │
│  │ pages/ 三步向导 │ ───────────> │ commands/  (薄命令层)                      │    │
│  │ stores (Zustand)│ <─────────── │ services/  配置编排 / 引擎 / VPN / 订阅 /  │    │
│  │ components/ UI  │   事件/状态   │            检测 / SSH / 系统代理 / 日志    │    │
│  └───────────────┘               └───────┬───────────────┬───────────────────┘    │
│                                          │               │                        │
│                                  ┌───────▼──────┐ ┌──────▼─────────┐              │
│                                  │ labvpn-core  │ │   platform/    │              │
│                                  │ 纯逻辑库      │ │ (mac/win/linux)│              │
│                                  └──────────────┘ └──────┬─────────┘              │
└──────────────────────────────────────────────────────────┼────────────────────────┘
                    │ 子进程(用户态)                       │ helper IPC (仅 TUN 模式)
          ┌─────────▼─────────┐  ┌──────────▼──────┐  ┌──▼──────────────┐
          │ mihomo（核心）     │  │ fdu-connect     │  │ labvpn-helper   │
          │ TUN / 混合代理端口 │  │ 校内 VPN(SOCKS) │  │ (root/admin)    │
          │ REST 控制 API     │  │ 默认 11080      │  │ 托管 mihomo+TUN │
          └─────────┬─────────┘  └──────────┬──────┘  └─────────────────┘
                    │                       │
                    └────── 校内规则 → 对应学校 ───┘
                             其余 → 订阅节点 / 直连 / SSH
```

**职责边界**

- mihomo：唯一流量入口与规则决策者（TUN 或系统代理），提供 REST API（代理组、延迟、流量、连接）。
- fdu-connect 提供校内 SOCKS5 出口（主校默认 `127.0.0.1:11080`），由 mihomo 作为 `socks5` outbound 使用。托管时还可配置一条校内端口转发。
- labvpn-helper：只在 TUN 模式使用，root 身份启动并守护 mihomo；不做任何业务决策。
- Rust 应用层：配置真相源、生成 mihomo 配置、编排生命周期、系统集成。
- React 负责渲染、表单交互、报错翻译和节点筛选。mihomo 配置由 Rust 生成。

混合代理端口（默认 `7897`）同时接受 HTTP 和 SOCKS5。被占用时首页提示原因，点「一键修复」换号并连接。内部控制端口冲突时可以自动避让。macOS 会让 root 核心用过的端口在约 30 秒内无法由普通用户绑定，这时没有程序在监听，不算被占用：系统代理会跟随实际端口，所以这次连接临时换到附近的端口，不改设置。校内 SOCKS5 是独立出站端口，即使因处于校内暂未连接，也不会分配给控制接口。托管端口被占用时自动换号并保存。复用模式先连接配置的回环地址，再做无认证 SOCKS5 握手，也支持监听所有地址的外部服务。连接被拒绝，或连接超时且回环端口可以绑定时，才提示没有程序监听。握手结果不用于推断进程归属或远端可达性。

可选的单条校内端口转发由托管的 fdu-connect 提供，不是 `school` SOCKS5 出站的前置条件。LabVPN 校验回环监听地址、IPv4 目标和端口隔离，按 TCP/UDP 检查绑定后才登录。`[[port_forwarding]]` 位于 TOML 末尾，避免将根级的 DNS 和域名配置读入转发表。托管启动检查 SOCKS5 和转发监听，登录测试只使用临时 SOCKS5。

## 3. 进程模型与两种运行模式

| 模式 | 谁运行 mihomo | 权限 | 能力 | 默认 |
|---|---|---|---|---|
| **系统代理模式**（user） | GUI 子进程 | 用户态 | HTTP/SOCKS 代理生效；非代理应用（裸 TCP/IP）不接管 | 回退 |
| **TUN 模式**（helper） | helper 子进程 | root/admin | 按系统路由接管流量，包括直接访问校内 IP 的 SSH 连接 | 首选 |

- macOS 和 Linux 一次安装由 launchd 或 systemd 托管的 helper。断开后服务常驻，核心停止。Windows 通过 UAC 按需启动 helper，断开后退出，再连接 TUN 会再次弹 UAC。点「重新连接」可复用仍有响应的 helper，不再弹 UAC。LabVPN 自己的授权说明窗口首次确认后不再显示。
- Windows 拒绝 UAC 或启动 helper 失败时，连接可回退到系统代理模式。首页提示「没能让所有软件使用 LabVPN，目前只有浏览器等软件可用」。是否接管系统代理由 `engine.systemProxy` 决定。
- 两种模式共用一份应用配置。生成器根据实际模式决定是否生成 TUN 配置。

未连接时测速会临时启动独立的用户态 mihomo，工作目录为 `node-test/`。它只测延迟，不测带宽。不开代理入口，不申请提权，不改系统网络。测完或取消后关闭。详见 §6.2。

## 4. 数据流

### 4.1 配置 → 生效

```
用户编辑(前端表单)
  → invoke("save_config", { config, secrets })  # 配置和凭据分别保存
  → AppState::save_config_with_secrets() → save_config()
  → config://changed                         # 界面调用 get_config 读回配置
已连接时点「应用更改」
  → services::orchestrator::apply_config()
       1. 停止测速，恢复系统代理，停止运行中的核心
       2. 比较两校登录参数，核验本地握手，按需登录
       3. rules::build() + generator::generate()  # 生成分流规则和 YAML
       4. GUI 或 helper 启动核心并验证监听器
       5. 热切换校内组和订阅出口，按需接管系统代理
```

### 4.2 流量路径（离校，TUN 模式）

```
应用 → TUN(mihomo) → 规则匹配
  ├─ 复旦校内地址 → 🎓 校内 → 🏫 校内 VPN（SOCKS5，默认 11080）
  ├─ 双校的同济地址 → 🎓 同济 → 🏫 同济 VPN
  ├─ SSH 绑定域名/CIDR          → 🐧 SSH 转发 → ssh outbound（公网服务器）
  ├─ CN 域名/IP                 → DIRECT
  ├─ 广告域名                    → REJECT
  └─ 其他                       → 🚀 代理 → proxy-provider(订阅) → 机场
```

### 4.3 流量路径（校内）

校园网检测命中且启用「在学校里自动不走 VPN」时，`🎓 校内` 组切到 `DIRECT`，跳过对应的 fdu-connect。双校时只跳过复旦，同济保持连接。离校后先恢复校内 VPN，再切换出口。校内端口变更或需要加载网关下发的新规则时会重建核心。

### 4.4 校园网检测

`labvpn-core/src/probe/mod.rs` + `apps/desktop/src-tauri/src/services/campus.rs`

信号（投票 + 置信度）：

| 信号 | 说明 | 权重 |
|---|---|---|
| 复旦内网探测 | Ping `10.134.140.1`、TCP `10.176.52.2:443` 和 `10.203.8.198:443`、UDP 和 TCP `202.120.224.26:53` | 50–100 |
| 本地 IP 段 | 物理网卡地址命中 `10.188.0.0/16`、`202.120.0.0/16`、`2001:da8:8001::/48` | 80 |
| Wi-Fi SSID | 名称中包含 `fdu` 或 `fudan`，忽略大小写 | 命中 70，未命中 20 |

探测优先绑定物理接口，排除 `utun` 等虚拟网卡。有效 Ping 成功时置信度为 100%。校内 IP、复旦 SSID 或权重至少为 90 的可靠探测命中时，置信度至少为 90%。否则，命中权重占比达到 50% 才判为校内。无法验证物理路径的结果不参与校内判定。

- macOS：`setsockopt(IPPROTO_IP, IP_BOUND_IF, ifindex)`（免提权）
- Windows 使用系统 ICMP 接口完成 ICMP 探测，TCP/UDP 使用套接字，全部绑定物理网卡的 IPv4 源地址。存在 TUN 且绑定失败时，该结果不参与校内判定。
- Linux：尝试按接口索引绑定；平台或权限不允许时仅使用 IP 段/SSID 信号。

结果结构为 `CampusStatus { on_campus, confidence, reliable, signals, checked_at, interface, manual_override }`。`CampusTracker` 保存生效状态并处理防抖，可靠的进入校园网结论需要连续两次确认，可靠的离开校园网结论需要连续三次确认。已有生效状态时没有可靠证据会保持该状态。待确认期间后台每隔 10 秒重检，其他时间每隔 60 秒重检。用户连接或应用设置时会重置跟踪器并立即采用一次结果，手动覆盖优先。关闭自动检测时，后台轮询停止检测，连接流程按校外兜底值处理，手动重新检测仍会执行一次检测。

### 4.5 校内 VPN 默认路由（fdu-connect `proxy_all`）

fdu-connect 的 SOCKS 出口默认按“RVPN 域名/网段规则”决定走隧道还是直连：未被规则收录的目标
（典型是解析到公网 CDN 的域名，如旦挞的 `static.fduhole.com`）会被它判为直连。该连接随后又被
mihomo TUN 抓回，并按 `nameserver-policy` 用校内 DNS 解析（离校不可达），最终请求反复失败。

在 LabVPN 管理的 EasyConnect 模式下，生成的 `config.toml` 默认写入 **`proxy_all = true`**。可在「校园网 → 高级选项」关闭「校园 VPN 默认路由」。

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
2. **标准输入一直保持打开。** 正常断开或退出时，主程序关闭输入管道，通知 MotionPro 注销会话。最多等 3 秒，超时就结束进程。
3. **短暂断网由 fdu-connect 恢复**：用原会话重建隧道，不重新提交密码。
4. **结束原因**：登录失败输出 `VPN client setup error:`，会话被网关结束输出 `VPN session ended:`。`services/vpn_ending.rs` 据此给出说明，并判断能否自动重试。密码被拒绝或在别处登录而下线时，`SignInHold` 记住这组账号密码，自动流程不再提交，直到用户主动连接或修改密码。
5. **掉线立即通知**。连接程序退出会唤醒监控任务，不等 15 秒一次的检查。单校模式将校内组切到直连。双校模式只把失效学校的出口切到 `REJECT`，恢复后切回。
6. 网关下发全量路由时，主程序只从中提取学校域名和私网网段。同济另有一条内置的 `100.64.128.0/17` 规则，优先于 LAN 直连。见 [RULES §3.1](RULES.md#31-按学校调整的校内规则)。

VPN 监控、代理核心看门狗与用户操作共用一把连接锁。两个后台任务各自每隔 15 秒检查一次，最多等锁 5 秒，超时跳过本轮。

### 4.9 双校连接

`campusVpn` 保持单校配置格式，双校开启后作为复旦连接。`tongjiVpn` 默认关闭，仅保存启用状态、托管方式、账号、回环端口和额外域名。托管时固定使用同济 MotionPro 网关，并通过原有的按网关隔离的密钥引用读取密码。不会复制复旦会话、密码、转发、探测目标或自定义可执行文件。

桌面进程为每校持有一个 `VpnManager`。托管模式的 PID 和临时配置分别写入 `vpn/` 和 `vpn/tongji/`。连接事务由同一把锁串行编排，先保留或启动复旦连接，再准备同济连接。退出、取消和失败回滚覆盖两个管理器。一个 mihomo 进程负责全部分流，TUN 与系统代理各只有一个管理者，helper 协议和权限不变。

两校的状态事件分别为 `vpn://status` 和 `vpn://tongji`。托管退出立即通知监控。双校复用模式每轮只检查本机 SOCKS5 握手，不重启外部服务。失效时将对应组切到 `REJECT`，恢复连接后切回本校。复旦校内跳过使用 `DIRECT`，不会停用同济。

托管的 aTrust 和 MotionPro 最短每 15 秒检查一次本机 SOCKS5 握手。EasyConnect 最短每 60 秒做一次隧道 TCP 探测，主探测失败时可用校内 DNS 复核。连续 3 次失败后，EasyConnect 自动重启 fdu-connect。aTrust 和 MotionPro 再握手一次，仍无响应才重启。每校 30 分钟内最多尝试恢复 3 次。托管登录被拒绝时保留人工处理流程，避免反复提交密码。

## 5. 配置模型（`labvpn-core/src/config.rs`）

```rust
AppConfig {
  version: u32,
  subscription: SubscriptionConfig { url, name, active_id, profiles, update_interval_hours, user_agent, use_remote_provider, fetch_mode, .. },
  campus_vpn: CampusVpnConfig { enabled, managed, protocol, username, password_ref, server, port, totp_secret_ref,
                                socks_port, binary_path, auto_detect_campus, skip_when_on_campus,
                                probe_targets, campus_cidrs, extra_args, port_forwarding, .. },
  tongji_vpn: TongjiVpnConfig,
  ssh_proxy: SshProxyConfig { enabled, host, port, username, auth: Password | PrivateKey, password_ref,
                              private_key_path, private_key_passphrase_ref, routes: Vec<SshRoute>, .. },
  node_selection: NodeSelectionConfig,
  analytics: AnalyticsConfig,
  routing: RoutingConfig { preset: RoutingPreset, custom_rules, custom_rules_high_priority,
                           adblock, dns, imported_rules, .. },
  engine: EngineConfig { mixed_port, controller_port, controller_secret_ref, tun: TunConfig,
                         allow_lan, ipv6, system_proxy, connect_on_launch, log_level, .. },
  ui: UiConfig { theme, theme_preset, language, tray, auto_launch, setup_completed, .. },
  update: UpdateConfig,
}
```

- 密码和密钥通过 `password_ref` 等字段引用本机密钥库。订阅链接直接保存在配置中，包含各档案的 URL。
- 配置落盘：`app_data/config.json`；生成物：`app_data/core/config.yaml`；订阅缓存：`app_data/profiles/`；日志：`app_data/logs/`。
- 读取旧配置时调用 `AppConfig::migrate_json`，按版本迁移并补齐默认值。

## 6. mihomo 配置生成管线（`labvpn-core/src/generator/mod.rs`）

输入为 `AppConfig` 和 `RuntimeContext`，后者包含两校连接状态、订阅来源、SSH 凭据、出口网卡和路由信息。
输出为 `GeneratedConfig { yaml, warnings, stats, plan }`。

生成内容包括以下各项。

1. **基础**。`mixed-port`、`allow-lan`、`mode`、`log-level`、`external-controller`、`secret`、`ipv6`。直连预设使用 `direct`，其余预设使用 `rule`。
2. **DNS**：fake-ip、`nameserver`、`proxy-server-nameserver`、`nameserver-policy`（校内域名 → 校内 DNS）、`fake-ip-filter`
3. **TUN**（仅 TUN 模式）：`stack`、`auto-route`、`auto-detect-interface`、`dns-hijack`、`route-exclude-address`（VPN 服务器 IP）
4. **proxies**。`🏫 校内 VPN`、双校时的 `🏫 同济 VPN`（socks5）和 `🖥 SSH-<host>`（ssh outbound）。
5. **proxy-providers** 使用 HTTP 或本地文件加载订阅。分享链接由应用转换为本地文件。
6. **proxy-groups**：见 `docs/RULES.md` 的拓扑常量
7. **rule-providers**。按分流设置使用内置、内联或远程规则。
8. **rules**：由 `rules::build()` 生成的最终有序列表
9. **sniffer / profile**。域名还原、保留 fake-ip 缓存。节点选择由应用管理。
10. **warnings**。编排层把生成诊断写入日志，只将影响使用的提示放入 `engine.warnings`。

> 启动前校验应用配置。启动后检查控制 API 和混合代理端口。TUN 模式还要确认 TUN 与自动路由已启用。`mixed` 和 `system` 协议栈的 TCP 要经过系统防火墙，因此 Windows 还会连接一次只经过 TUN 的地址（`198.18.255.254:80`，核心在本机完成握手）。3 秒没有回应说明被防火墙丢弃，用 `PATCH /configs` 改成 `gvisor`，只对本次连接有效。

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

下图表示连接流程。`EngineStatus.state` 的取值为 `idle`、`starting`、`running`、`stopping`、`error`。两校使用各自的 `VpnStatus`。

```
                ┌──────────────┐
   启动/手动 ──> │   Idle       │
                └──────┬───────┘
   配置合法且用户连接  │ start()
                ┌──────▼───────┐   detect campus → on_campus && skip
                │  Detecting   │───────────────┐
                └──────┬───────┘               │
                       │ 需要校内 VPN          │ 校内跳过本校 VPN
                ┌──────▼───────┐        ┌──────▼───────┐
                │ 连接校内 VPN │        │ 本校直连     │
                └──────┬───────┘        └──────┬───────┘
                       │ 核心就绪后可部分连通   │ 双校仍连接同济
                ┌──────▼───────────────────────▼────┐
                │            Running                 │  ← 组热切换、订阅更新、健康检查
                └──────┬───────────────┬─────────────┘
                       │ 用户停止       │ 核心崩溃
                ┌──────▼───────┐ ┌─────▼────────┐
                │  Stopping    │ │ 自动恢复     │ 每隔 15 秒检查，10 分钟内最多尝试 3 次
                └──────────────┘ └──────────────┘
```

状态事件包括 `engine://status`、`traffic://update`、`campus://status`、`vpn://status`、`vpn://tongji` 和 `nodes://delay`。`AppState::save_config` 保存后发出无内容的 `config://changed`，界面收到后调用 `get_config`。校内失败原因通过对应学校的 `VpnStatus` 展示。仅 `state = error` 时返回 `errorKind`，取值见[故障排查](TROUBLESHOOTING.md#3-校内-vpn-登录失败)。

### 7.1 连接事务与回收

主窗口和托盘共用连接事务。断开、重新连接和正常退出先通过 `watch` 递增取消代次，唤醒端口准备、校园检测、订阅下载、域名解析、helper 和核心就绪等等待，通知两校登录及测速，再等待连接锁。已经发起的 Windows UAC 要等授权窗口返回，才能登记和回收提权句柄。测速登记按连接锁、订阅锁、测速锁的顺序进行。登记后只持有测速锁，收尾无需反向申请其他锁。订阅更新在释放订阅锁后才申请重载。

| 操作 | 处理 |
|---|---|
| 应用更改 | 重建核心。两校各自在 `VpnManager::start` 复查 SOCKS5 握手。配置及凭据未变且握手正常时保留进程。握手失败时回收该托管进程，在本次调用内重新登录。 |
| 断开或退出 | 等待测速和登录测试结束，尝试恢复系统代理租约，结束托管的 mihomo、fdu-connect 及其子进程，核实进程和端口，关闭 Windows 按需 helper。MotionPro 先关闭输入管道通知注销，最多等 3 秒才强制结束。 |
| 重新连接 | 在同一把锁内先完整断开再连接。启用 TUN 的 Windows 可以保留可用的提权 helper，重新启动其核心。 |
| 启动恢复 | 清理两校、登录测试、核心和测速目录的进程登记与临时文件，恢复代理租约，通知已运行的 helper 停止核心，等待用户连接。 |

只操作持有的子进程句柄或经核验的 PID。桌面端登记 PID、可执行文件绝对路径和监听器，兼容旧的数字 PID。恢复时 `crates/sidecar.rs` 核对系统报告的映像、完整启动参数及本机工作目录。无关进程、仅名称相同的进程和外部复用监听器均不接管。Windows 使用带 `KILL_ON_JOB_CLOSE` 的匿名 Job Object 管理 GUI 和 helper 各自的子进程。Linux 依靠正常清理和下次启动恢复，避免将退出信号绑定到短寿命的工作线程。

只有确认属于本程序且重试后仍存活的进程才会导致 `code = cleanup`，在 `detail` 提供进程、PID 和端口。无权访问的 PID 和僵尸进程直接丢弃登记。读取身份失败时最多重试约 0.5 秒，仍无法确认则记录警告并丢弃登记。进程退出后等端口释放最多 2 秒，超时只记录端口，不保留 PID。Windows Job 分配失败时记录警告，继续使用进程登记。上次清理失败后点连接会先重新恢复。退出清理的总时限为 15 秒，超时留待下次启动恢复。

托管校内端口冲突时跳过本程序仍持有的监听器，按原端口后的 50 个端口依次尝试，均不可用时由系统分配空闲端口。先保存再生成配置。`repair_ports` 以相同方式检查混合端口、控制端口和启用的托管校内端口，不改外部服务端口，不自动连接。首页「一键修复」在端口修复成功后读回配置并调用 `restart_engine`。端口调整、复用和常规路由说明只写日志。`engine.warnings` 只含影响使用的提示，格式为「中文 / English」。首页取当前语言显示，去重后最多 3 条。

## 8. 特权 helper 设计（`crates/labvpn-helper`）

**目标**是用 root/admin 权限运行 TUN 所需的 mihomo。界面和校内连接程序仍以用户身份运行。

- 二进制：`labvpn-helper`（与主应用一同打包，安装时复制到系统目录）
- 通信：回环 TCP `127.0.0.1:38471` + 令牌（`app_data/helper.token`，0600），JSON Lines 协议
- 协议版本为 2。App 和 helper 需要使用兼容的协议。macOS / Linux 服务版本不符时，先断开，再到「设置 → 高级设置 → 特权服务（TUN）」点「更新 / 重装特权服务（先断开）」。
- 命令集（白名单）：
  | 命令 | 参数 | 说明 |
  |---|---|---|
  | `ping` | - | 存活与版本 |
  | `startCore` | `config_yaml: string, assets: map<path,content>` | 写入工作目录（内置规则 + 附加资源）后启动 mihomo |
  | `confirmCoreReady` | `pid: u32, generation: u64` | App 验证控制接口、混合端口和 TUN 后，确认当前会话可清理临时配置 |
  | `stopCore` | - | 停止并等待退出 |
  | `restartCore` | `config_yaml: string, assets: map<path,content>` | 先停后起 |
  | `status` | - | 核心 PID、运行时长、最近错误 |
  | `shutdown` | - | 卸载/退出 helper |
- 敏感配置生命周期：每个会话使用 `config-<generation>.yaml`，不再用固定 2.5 秒计时器删除。仅当前 PID 和 generation 匹配的确认可删除当前会话文件；启动失败、停止、子进程退出及 helper 下次启动也清理配置。App 在确认前退出时，文件以 0600 保留至停止或下一次启动；目前尚无独立的确认超时回收机制。
- 连接事务：连接、断开、应用配置、校园切换、独立 VPN 操作和健康恢复共用异步锁。应用配置会重建 mihomo。校内 VPN 在启动参数或凭据变化、旧连接失去响应时重新登录。重建核心仍会中断经由它的现有 TCP/SSH 会话。
- 安全约束：
  - 只接受回环连接；令牌恒定时间比较；
  - 可执行文件固定为 helper 同目录的 `mihomo`（由安装时确定），请求无法指定路径；
  - 单次请求上限 8 MiB，读写超时各 30 秒。
  - 运行期不监听除回环外的端口；退出时确保子进程被回收。
- **TUN 自动路由自愈**（macOS，`crates/labvpn-helper/src/tun_guard.rs`）：
  mihomo 的 `auto-route` 偶发丢失下半区自动路由 `1.0.0.0/8 … 64.0.0.0/2`（实测 2026-10-27：
  核心未重启，但 `10.0.0.0/8` 落回默认网关，`ssh 10.x` 超时）。helper 从生成配置的
  `tun.route-exclude-address` 推导本会话应有的路由集合（两个默认半区扣除排除地址，
  并跳过保留网段 `0.0.0.0/8`，与 sing-tun 安装结果一致），每隔 2 秒校验一次路由表，
  缺失即用 `/sbin/route add` 补回，并把结果写入 `helper.log`。**禁止**补 `0.0.0.0/1`
  （实测手动添加会让 mihomo 所有出口连接 `network is unreachable`，等于断网）。
  Windows / Linux 暂不启用（路由安装方式不同，交给核心自身管理）。
- 安装方式：
  | 平台 | 安装 | 降级 |
  |---|---|---|
  | macOS | `/Library/LaunchDaemons/app.labvpn.helper.plist` + `launchctl bootstrap system` | 系统代理模式 |
  | Linux | `/etc/systemd/system/labvpn-helper.service` + `systemctl enable` 和 `systemctl restart` | 系统代理模式 |
  | Windows | 无服务（避免 SCM 复杂度）：按需以 UAC 启动 helper 进程 | 系统代理模式 |
- **更新 macOS / Linux 服务**（`service.rs`）：新文件先写到安装目录再改名替换。直接覆盖运行中的程序，Linux 会拒绝，macOS 会按旧签名校验并立即结束新进程。程序文件归 root、权限 0755。旧服务退出前 `launchctl bootstrap` 会失败，最多重试 8 秒。界面查到服务已安装却没有响应时，再确认一次，然后提示重新安装。
- **Windows 按需启动**（`services/helper.rs` + `platform/elevation.rs`）：
  - TUN 已开启、helper 未运行且连接由用户发起时请求授权。断开后，在「设置 → 高级设置 → 特权服务（TUN）」也可点「启动特权服务」或「停止特权服务」。后台自动恢复只使用已在运行的 helper，不弹窗。
  - 启动：`ShellExecuteExW` 的 `runas` 运行随包附带的 `labvpn-helper serve … --parent-pid <主程序进程号>`。参数按 C 运行时规则加引号，安装目录和用户名可以含空格或中文。
  - 路径：Tauri 给出的安装目录带 `\\?\` 前缀，启动前去掉。核心按启动路径登记防火墙放行规则，带前缀时登记失败，也不报错。
  - 就绪：等到版本与协议都和主程序一致。同版本已在运行时直接使用，旧版本先停止并释放端口。进程提前退出时，从 `helper.log` 读取本次写入的错误，不等超时。
  - 用户拒绝或启动失败时，回退到系统代理模式。具体原因写入日志，首页提示当前的软件范围。
  - 清理时先用本机令牌发起 `ping`，只向认证成功且符合协议的 helper 发送停止命令。无响应、认证失败或端口被保留时只记录警告。临时 helper 收到 `shutdown` 后退出，Windows 另核实持有的提权进程句柄。helper 按接收连接的顺序核对启停请求，丢弃晚于断开才处理的旧启动请求。崩溃或被安装程序结束时，helper 等到主程序进程消失，停止核心后退出。标准用户借用其他管理员账号授权时，helper 可能无权等待主程序，此时只依赖 `shutdown`。
  - `helper install` 在 Windows 上返回错误。旧版返回成功却什么也没做，主程序随后一直等不到响应。

## 9. 平台差异矩阵

| 能力 | macOS | Windows | Linux |
|---|---|---|---|
| 系统代理 | `networksetup -setwebproxy/-setsocksfirewallproxy` | WinINet 注册表 + `InternetSetOption` 通知 | GNOME `gsettings`（KDE 暂不支持，提示手动） |
| 探测绑卡 | 按接口索引绑定 | 暂未绑卡，无活动 TUN 时允许默认路径探测 | 按接口索引尝试绑定 |
| 自启 | LaunchAgent（`tauri-plugin-autostart`） | 注册表 Run / 启动项 | `~/.config/autostart` |
| 服务日志 | `log show`/文件 | 文件 | `journalctl -u labvpn-helper` |
| 应用数据 | `~/Library/Application Support/app.labvpn.desktop` | `%APPDATA%\app.labvpn.desktop` | `~/.local/share/app.labvpn.desktop` |
| 进程名规则 | `PROCESS-NAME,fdu-connect` | `PROCESS-NAME,fdu-connect.exe` | `PROCESS-NAME,fdu-connect` |

## 10. 安全模型

1. `services/secrets.rs` 的 `SecretStore` 使用 AES-256-GCM 将凭据加密保存在 `secrets.enc`。优先用本机标识派生密钥，无法获取时使用本地保存的备用标识。
2. 渲染进程零文件系统权限：只在 `capabilities/default.json` 开最小命令集合（自定义命令 + 必要插件）。
3. 子进程：路径白名单（应用自带或用户显式选择的二进制）、参数数组、超时、环境变量最小化。
4. 应用日志会处理凭据、会话和 mihomo URL。导出的诊断文件按 §12 遮盖。原始 `core.log` 仍可能含敏感信息。
5. `scripts/fetch-sidecars.mjs` 下载后记录 SHA256 摘要的前 16 位。该日志不代表已与预设校验和比对。

## 11. 关键扩展点

| 扩展点 | 位置 | 方式 |
|---|---|---|
| 规则预设 | `crates/labvpn-core/src/config.rs` 和 `rules/` | 扩展 `RoutingPreset` 及对应的规则生成逻辑 |
| 订阅格式 | `crates/labvpn-core/src/subscription/` | 通过 `prepare` 识别格式，协议解析放在 `links/` |
| 新出口协议 | `generator/mod.rs` 的 `build_proxies` | 映射到 mihomo 支持的出口 |
| 新平台 | `platform/` | 增加平台实现和条件编译分支 |
| 新提权操作 | `docs/ARCHITECTURE.md` §8 协议 | helper + 客户端 + 测试先行 |
| UI 主题 | `apps/desktop/src/styles/index.css`、`watermelon.css`、`desktop.css` | 维护主题变量、插画和布局样式 |

## 12. 可观测性

登录、清理、测速的步骤日志记录阶段、轮次、PID、端口和进度，不写入认证输入、会话值、订阅地址或节点服务器地址。fdu-connect 原始行经过凭据和会话脱敏后进入应用日志及登录诊断。mihomo 的应用日志保留拨号结果、节点、命中规则和系统错误，URL 只保留协议和主机。helper 将核心标准输出与错误直接追加至本机 `core.log`，应用读取时才处理 URL。原始文件可能含敏感内容，分享前需要单独检查。

- `services/logs.rs` 在内存保留最近 2000 条日志。`logs/app.log` 按天或达到 8 MiB 时归档，归档保留 7 天。侧栏「高级 → 运行日志」可筛选和刷新。「复制全部」复制筛选结果。「清空内存日志」不删除日志文件。
- 健康检查：核心 `GET /version`、组延迟、fdu-connect 端口探测、订阅刷新结果。
- 点「设置 → 遇到问题 → 导出诊断信息」，在日志目录生成 `diagnostics-YYYYMMDD-HHMMSS.json`。内容包括配置、系统环境、引擎、校园 VPN 和校园网检测状态，以及最近最多 300 条日志。导出时对整份文本遮盖订阅链接里的令牌、学号、SSH 服务器和用户目录，不含成功访问的连接记录，随后打开日志目录。节点名和连接失败的目标仍会保留。

## 网络分析（stats）

- 后台采样任务（`services/stats.rs`）：每 5 秒读取 mihomo `/connections`，按代理链分类增量流量；
  定时通过公网回显服务探测直连和混合代理端口的出口 IP。识别到 AI 平台域名时，另行记录连接链中的出口。
- 数据仅写本机 `stats/*.jsonl`（按天滚动，保留天数可配置），命令 `get_analytics` / `get_ai_exposure`
  负责聚合返回给「高级 → 流量统计」。
- 统计数据保存在本机。回显服务测到的 IP 不能证明某次 AI 平台请求实际使用了该 IP。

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

配置信封中的 `ui.autoLaunch` 来自实际登录项，配置持久化字段仅保留兼容。启动恢复在 `services/startup.rs` 中持有连接锁。恢复失败后保存原因，下次连接前重试。也可在「高级 → 运行日志 → 代理环境与运行检查」点「安全断开并恢复」。helper 的 `stopCore` 必须在 10 秒内返回明确的停止状态。卸载或临时启动 helper 同样串行并要求已断开。

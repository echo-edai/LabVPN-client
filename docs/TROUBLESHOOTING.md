# 故障排查（Troubleshooting）

> 出问题的第一件事：打开「日志」页（或 设置 → 导出诊断包），查看最近错误。
> 诊断包包含脱敏配置、系统环境、引擎/VPN/校园网状态与最近日志。

## 1. 无法连接

| 排查 | 操作 |
|---|---|
| 配置不完整 | 总览/向导会给出字段级错误（红色）；补齐后再连接 |
| 端口被占用 | 设置 → 引擎 → 修改混合端口（默认 7897）或控制端口（9097） |
| 核心缺失 | 日志出现「找不到 mihomo 核心」：重新安装或运行 `npm run sidecars` 后重启 |
| helper 未就绪 | TUN 模式需要 helper；macOS / Linux 在设置页安装，Windows 在连接时的授权窗口选「是」。也可以先使用系统代理模式 |
| 订阅失效 | 订阅页点「刷新」；检查机场是否到期/流量用尽（订阅页显示） |

## 2. 无法访问校内资源（10.x / *.fudan.edu.cn / *.tongji.edu.cn）

1. 「并行配置 → 校内 VPN」的登录测试必须成功。
2. 确认当前为 **TUN 模式**：系统代理模式无法接管裸 IP 流量（例如 `ssh 10.x`、数据库客户端）。
3. 检查分流组：总览「代理组」中 `🎓 校内` 应为 `🏫 校内 VPN`（校外）或 `DIRECT`（校内）。
4. 若在校园网却仍走 VPN：总览点「重新检测」，或把网络位置设为「自动」。
5. 若内网仍不通，检查是否与其他 TUN（Clash/Shadowrocket）冲突：先退出它们的 TUN 模式。
6. aTrust 只能访问学校为你的账号开放的资源。能登录但个别校内地址打不开时，先向学校确认权限；
   已有权限但没有走 VPN 的地址，按[用户指南](USER_GUIDE.md#校内-vpn)第 6 条补充。

### 双校中只有一校可用

- 到「总览」检查两个学校的状态和端口。复旦在校内可能显示校内直连。双校模式下，失效的出口会切到 `REJECT`，另一校继续工作。
- 托管模式请核对发生错误的学校，按提示重新认证。复用模式请检查对应的本机服务和端口。重启该服务后等待下一次握手检查。
- 若使用智能分流却命中另一校，请用完整域名测试，再检查高优先级手写规则和同济网关下发的网段。两校同 IP 时可手动指定一个出口，详见[双校分流](RULES.md#32-双校分流)。
- 从单校切换后若有正在使用的终端连接，请先保存工作。应用更改会重启代理核心，现有 TCP 连接可能断开。

### 同济服务器 SSH 排障

在「分流诊断」中输入服务器 IPv4 地址。如果目标位于 `100.64.128.0/17`，校外使用同济 VPN 和智能分流时，预计出口应为「🎓 校内」。若仍显示 LAN 直连，检查当前学校、本机直连子网和最高优先级手写规则。旧版缺少这条规则时，可在自定义规则中加入 `IP-CIDR,100.64.128.0/17,🎓 校内,no-resolve` 并启用最高优先级。

Mac 使用系统代理模式时，终端 SSH 可以显式指定 LabVPN 的 SOCKS5 混合端口。下例使用默认端口 `7897`，请按实际配置替换端口、用户名和地址。

```sh
ssh -o 'ProxyCommand=/usr/bin/nc -X 5 -x 127.0.0.1:7897 %h %p' 用户名@服务器地址
```

SSH 使用 TCP，普通校内 SOCKS5 连接无法转发 ICMP。验证 SSH 时请以服务响应和登录结果为准。

### 2.1 校内网站「时好时坏」/ 旦挞等 App 部分功能打不开

典型症状（`core.log` 中可复现）：

```
[TCP] ... (Danta) --> static.fduhole.com:443 match RuleSet(FDUDomain) using 🎓 校内[🏫 校内 VPN]
[TCP] dial DIRECT (match ProcessName/fdu-connect) ... --> static.fduhole.com:443
      error: dns resolve failed: all DNS requests failed, first error: server failure: REFUSED
```

原因：这类域名解析到**公网 CDN**，fdu-connect 的 RVPN 规则判定为“直连”，该直连连接又被 TUN 抓回，
mihomo 按 `nameserver-policy` 用校内 DNS（`202.120.224.26`）解析 → 离校不可达 → 请求反复失败。

处理：保持「校内 VPN → 高级 → **校园 VPN 默认路由**」开启（默认已开）。开启后交给校内 VPN 的流量
全部走 RVPN 隧道，不会再出现“VPN 内部二次直连”。若你手动关过它，重新打开并重连即可。

## 3. 校内 VPN 登录失败

| 日志关键字 | 原因 | 处理 |
|---|---|---|
| `account has been locked or disabled`（同济） | v0.3.0 默认使用的 aTrust 网关 `vpn2.tongji.edu.cn` 只接受学校另外开通的账号，不代表你的账号被锁 | 升级后「接入协议」选 MotionPro，填写统一身份认证的账号和密码 |
| `VPN 网关没有接受这组账号密码` | 账号或密码错误；账号登录时需要短信验证码（暂不支持）；已毕业离校的账号到期停用 | 先在学校的统一身份认证网页确认能登录，再重新填写。LabVPN 不会自动重试，以免锁定账号 |
| `已通过登录，但网关没有建立隧道` | 账号没有开通 VPN，或正在其他设备使用 | 退出其他设备后重连；仍不行时向学校确认权限 |
| `VPN 会话已被网关结束` | 可能是其他设备用了同一账号，也可能是会话到期 | 确认其他设备无需保持连接后再点「重连」。单校模式下学校的公网页面改为直连。双校模式下只暂停掉线学校的出口 |
| `无法连接 VPN 网关` | 网络不可达，或当前就在校内：学校的 VPN 通常只供校外使用 | 检查网络和服务器地址；在校内直接访问即可 |
| `VPN 网关证书校验失败` | 当前网络把网关域名指向了别的服务器 | 密码没有发出。检查 DNS 和其他代理，或换一个网络 |
| `这个服务器没有 MotionPro 登录页` | 服务器地址填错 | 同济填写 `vpn.tongji.cn` |
| `invalid redirect url: data not found`（Windows） | v0.2.2 及更早版本的登录窗口会先用掉一次性授权码，网关随后拒绝登录 | 升级到 v0.3.0 |
| `aTrust 网关拒绝了这次登录` | 授权码过期，或账号没有 VPN 权限 | 重新连接一次；多次出现时向学校确认账号的 VPN 权限 |
| `SMS code verification failed` | 需要短信验证码 | 该场景需在手机端完成一次验证，或配置 TOTP |
| `password` / `登录失败` | 账号或密码错误 | 重新填写密码；确认没有校园网欠费 |
| `Initial FDU-Connect failed` | 网络不可达/服务器变更 | 检查服务器地址与学校选择是否正确 |
| 超时 45s | 被其他代理劫持/防火墙 | 关闭其他 TUN；确认能直连 VPN 服务器的 443 端口 |
| `fdu-connect 可执行文件不存在` | 安装不完整，或被安全软件隔离 | 重新安装；检查安全软件的隔离记录 |

> 反复失败可能触发学校侧临时封禁；请间隔几分钟再试。

## 4. 校园网检测不准确

- 信号列表会显示每个探测结果与耗时，便于判断。
- 在校园网但显示「校外」：
  - 检查是否被其他 TUN 抢占路由（检测已绑卡，通常不受影响）；
  - 确认本机 IP 命中 `10.188.0.0/16` 或 `202.120.0.0/16`；
  - 第 2 步「高级」中增加可用内网探针（如 `10.176.52.2:443`）。
- 在校外但显示「校内」：把网络位置设为「校外」，或检查是否有同名 SSID 热点。
- 以上网段与探针属于复旦。同济没有内置依据，默认按校外处理；填写一个只有校内能 ping 通的地址后才会自动判断。
- 手动强制优先于自动检测，适合演示/固定场景。

## 5. 订阅导入失败

- 「订阅地址」应填写 HTTP、HTTPS 或 `file://` 地址。单个节点链接可以保存为 UTF-8 文件，通过文件地址导入。
- 支持 Clash / mihomo YAML、逐行分享链接及 Base64 链接列表。若提示跳过链接，请核对协议、端口、编码和传输选项。支持 SS、SSR、VMess、VLESS、Trojan、Hysteria 2。
- 分享链接的远程更新开关会自动关闭。点「刷新」更新本地节点。整份链接列表解析失败时，原有缓存仍可使用。
- HTTP 403/404：地址失效或有 UA 限制；可在设置中调整 User-Agent（高级）。
- 流量为 0 或节点为空：机场返回了错误页，用「测试地址」查看。
- 订阅 token 泄露风险：日志/诊断包已脱敏；截图分享前请留意。

## 6. TUN 模式相关问题

| 现象 | 处理 |
|---|---|
| 设置页提示 helper 未安装 | macOS / Linux 点「安装特权服务」，按系统弹窗授权 |
| Windows 报「未收到特权服务的响应 / No response from the updated helper」 | v0.2.2 及更早版本的安装按钮在 Windows 上没有真正启动服务，升级到 v0.3.0。新版若启动失败，会直接显示 `helper.log` 里的原因 |
| 主程序已更新，设置里的特权服务还是旧版 | 主程序和系统特权服务独立更新。使用随附正确 helper 的新包，先断开 LabVPN，再到「设置 → 特权服务（TUN）」更新并确认管理员授权。完成后核对特权服务版本。 |
| macOS 安装后仍不可用 | 检查 `/Library/LaunchDaemons/app.labvpn.helper.plist`；`launchctl print system/app.labvpn.helper` |
| Linux 安装失败 | 需要 `pkexec`/`sudo`；AlmaLinux 可 `sudo dnf install -y polkit` |
| Windows 每次打开 LabVPN 后首次连接都弹管理员授权 | 设计如此：不安装系统服务，每次打开只授权一次。选「否」会改用系统代理，下次连接再询问；不需要 TUN 时在「设置」中关闭「启用 TUN 模式」 |
| 开启 TUN 后无网络 | 关闭其他 TUN；尝试 TUN 协议栈切换为 `gvisor`；把 MTU 降到 1400 |
| TUN 与公司 VPN 冲突 | 在设置中把公司 VPN 服务器加入「路由排除地址」 |
| 裸 IP 不通（`ssh 10.x` 超时，网页/订阅却正常） | 先看 `helper.log` 是否有「TUN 自动路由缺失，已补回」——那是 helper 在自愈。若仍不通：重连一次；`route -n get 10.134.142.226` 应显示 `interface: utun*`（不是 `en0`）；紧急可 `sudo route -n add -net 10.0.0.0/8 -interface utunX` 后重试 |
| 开了 VPN 但 `ping 10.x` 不通 | **这是正常的**：mihomo TUN 的 ICMP 只走本机 DIRECT（`core.log` 里 `[ICMP] ... using DIRECT`），不会进入校内 VPN 的 SOCKS5 隧道；判断连通性请用 `ssh` / `nc -z <ip> 22` / `curl`。详见 6.2 |

### 6.1 裸 IP（SSH / 数据库 / 内网）偶发不通

`ssh -vvv 10.x` 停在 `Connecting …` 后超时、连 `Connection established` 都没有，说明 TCP 没通；
而 `nc -X 5 -x 127.0.0.1:11080 <ip> 22` 能拿到 `SSH-2.0-OpenSSH_*`，说明校内 VPN 和服务器都正常。
此时多半是 mihomo 的自动路由丢了**下半区**（`1.0.0.0/8 … 64.0.0.0/2` 这组前缀）：
`10.0.0.0/8` 属于这个范围，包会从默认网关发到公网。

- helper（macOS）会在 3 秒内自动补回，`helper.log` 记录缺失/补回的具体前缀；
- 若自动补回失败，退出 LabVPN 重连（核心重启会重新安装完整路由）；
- 不要通过给 `~/.ssh/config` 加 `ProxyCommand` 来长期绕过——那会掩盖同类问题（本项修复前的老办法）。
- 注意：**不要**手动 `route add 0.0.0.0/1`——在 macOS 上这条路由会让 mihomo 的出口连接
  全部报 `network is unreachable`（表现为整机断网、聊天/网页全部失败）。保留网段
  `0.0.0.0/8` 必须留给系统。

### 6.2 为什么 `ping 10.x` 不通，但 `ssh` 可以

校内 VPN（fdu-connect）给 mihomo 用的是 **SOCKS5 代理，只承载 TCP**（生成配置里 `🏫 校内 VPN`
为 `type: socks5`、`udp: false`），ICMP 无法经它转发。mihomo 的 TUN 对真实 IP 的 ICMP 只有两种处理
（`listener/sing_tun/prepare.go`）：

- fake-ip 域名探测 → `using fake ping echo`（本地伪造回显，不代表真实连通）；
- 其余 ICMP → `using DIRECT`（本机 raw socket 从物理网卡直接发出，**不经过规则/隧道**）。

所以离校时 `ping 10.134.142.x` 会从家宽/热点发往公网后丢包，**与 VPN 是否正常无关**。
判断校内连通性请用 TCP：`nc -z 10.134.142.226 22`、`ssh`、`curl -k https://10.x/`。

「运行日志」页现在有「校内 VPN」切换页，可只看 fdu-connect 的建连 / 重试 / KeepAlive 日志；
其中的握手超时、连接重置等错误会以 **warn** 高亮。点「分析 VPN 日志」会自动解析最近一次连接：
KeepAlive 成功率、隧道中断窗口（起止/时长/期间失败次数）、主要错误与结论建议（例如
「隧道被服务端/NAT 丢弃，但 fdu-connect 只在启动时授权、不会自动重新登录」）。

### 6.4 大量 `error: interface not found` / 连接成功率极低

旧版本 mihomo 配置依赖 `auto-detect-interface` 自动探测出口网卡；macOS 换网、热点切换、
helper 重启或系统唤醒后，探测结果会失效，所有裸 IP/DIRECT 连接会瞬间失败（日志里
`[TCP] ... error: interface not found`），表现为 `ssh 10.x` 成功率极低，但 ping/网页可能间歇正常。

v0.1.15 起连接时会**显式绑定当前物理默认网卡**（生成配置里的 `interface-name`），日志会打印
`出口网卡：en0（显式绑定，避免 interface not found）`。若仍看到该错误，检查日志里记录的网卡名
是否等于 `route -n get default` 的 interface，并重连一次让配置重新生成。

### 6.3 隧道被服务端丢弃 / 长时间中断

RVPN 数据面被服务端或 NAT 丢弃时，`KeepAlive` 会连续失败，表现为「用一段时间后 SSH 突然超时」。
v0.1.14 起 App 每 15 秒检查一次：**KeepAlive 连续失败 3 次即自动重启 fdu-connect（等效重新授权）**，
30 分钟内最多 3 次；日志页「校内 VPN」会记录 `[VPN事件] 自动重启 ...`。如果超过频率上限仍失败，
说明网络到 VPN 网关整体不通，先检查网络（热点/VPN 节点）或手动重连。

## 7. 与 Clash / Shadowrocket 冲突

- 同一时间只应保留一个 TUN 接管者。
- 若希望保留 Clash Verge，可让 LabVPN 使用系统代理模式，并由 Clash 指向上游？不推荐链路嵌套；
  建议直接用 LabVPN 统一分流（订阅导入功能等价）。
- fdu-connect 的 `-dial-direct-proxy` 在 LabVPN 托管的配置中为空（由 mihomo 统一分流），
  如果你手工改过旧配置，请勿再指向 Clash 端口，避免环路。

## 8. 系统代理无法设置/恢复

- macOS：`networksetup` 需要当前用户权限；公司 MDM 可能禁止修改网络设置。
- Linux：仅支持 GNOME `gsettings`；KDE/XFCE 请手动设置或使用 TUN 模式。
- Windows：写注册表后通过 WinINet 通知刷新；个别应用需要重启。
- 异常退出后系统代理可能残留：设置页「关闭系统代理」或重新启动应用会自动清理。

## 9. 性能与稳定性

- 首次启动会下载 geosite/geoip 数据（约 20MB），之后复用缓存。
- 订阅节点很多时「自动选择」测速会占用少量带宽，可在代理组面板手动指定。
- 日志级别调为 `debug` 仅用于排障，会产生大量日志。
- 应用崩溃/核心退出会在日志中显示退出码；引擎会自动尝试重启（见状态卡片）。

## 10. 反馈问题

请附上：

1. 操作系统与版本、LabVPN 版本（设置 → 关于）；
2. 「日志」页最近 50 行（注意脱敏）；
3. 「设置 → 导出诊断包」生成的文件路径；
4. 复现步骤与期望行为。

提交到 <https://github.com/echo-edai/LabVPN-client/issues>。

## 核心启动失败 / 控制端口未就绪

**现象**：提示「核心控制端口未就绪（60s 超时）」或「混合代理端口未监听」。

**原因与处理**：

1. **端口被其他代理软件占用**（最常见）：
   ```bash
   lsof -nP -iTCP -sTCP:LISTEN | grep -E ":(7897|9097|1080|11080)"
   ```
   - macOS：退出 Clash Verge / Shadowrocket / Surge 等；用 `scutil --proxy` 确认系统代理已关闭
   - Windows：退出 Clash for Windows / v2rayN / 其他 mihomo 客户端
   - 混合代理端口被占用时会明确报错。释放旧监听器，或在「设置 → 引擎」改混合端口并同步外部客户端。内部控制端口可以避让，不占用校内 SOCKS5 端口。
2. **上次异常退出遗留核心进程**：新版启动时会自动清理（校验 PID 文件 + 进程名）。
   手动处理：`pkill -f "app.labvpn.desktop/core/config.yaml"`。
3. **首次启动 geodata 下载慢**：v0.1.2 起 App 已内置 GeoSite.dat / geoip.metadb，不再联网下载。
4. **权限问题**：直接模式不需要 root；TUN 模式必须先安装特权 helper（设置页）。

排查顺序：日志页看 `core` 源的最后几行 → 确认端口占用 → 关闭其他代理软件 → 重试。

### 校内 SOCKS5 复用

`school` 出口要填原配置中 `school` 的本机 SOCKS5 监听端口，不是 `mixed-port`、控制端口或校内目标服务的端口。「测试 SOCKS5」通过只确认监听器接受无认证 SOCKS5 握手。若握手通过但校内资源不可达，再通过同一个混合端口访问你有权限的校内服务，核对日志里的校内组及实际出口。只有物理路径满足校园网检测且开启「校内自动跳过 VPN」时，才自动切成直连。

若确实需要单独的服务端口转发，检查「校内 VPN → 高级 → 一条校内端口转发」是否启用、是否为托管模式、目标是否为 `IPv4:端口`、本地回环端口是否被占用。托管启动会报告具体的绑定或就绪错误；监听就绪不代表远端服务可达。若 fdu-connect 在转发不可达的 TCP 目标时退出，应从「运行日志 → 校内 VPN」核对目标状态。此转发不是普通 `school` SOCKS5 分流所必需的。

### 控制端口可用但 TUN 并未接管

macOS 上 `Start TUN listening error: ... add route: 1.0.0.0/8: file exists` 表示 TUN 启动时发生路由冲突。mihomo 可能仍提供控制 API 和混合代理端口，但未安装 TUN 路由。旧版可能显示「TUN 全流量」，未显式使用代理的连接则仍可能从物理网卡直接出去。

- 修复版要求控制 API 返回实际启用的 TUN 和自动路由，才报告连接成功；初始化失败会清理失败的核心会话，并提示检查日志，不会把混合端口可用当成 TUN 就绪。
- 先结束依赖 LabVPN 的重要连接，再退出旧版、启动修复版，并在「设置 → 特权服务」更新 helper 后重连。若仍出现 `file exists`，查「运行日志 → 核心」，确认是否另有 TUN/VPN 使用同一前缀；不要清空路由表或删除归属不明的路由。
- 若服务显示地区不可用，浏览器或回显站点的 IP 不是该应用请求的出口证据。客户端日志可证明被 mihomo 观测到的请求命中哪条规则，但不能证明远端服务采用了哪些定位信号。Claude 的可用性另受 [Anthropic 支持地区政策](https://www.anthropic.com/legal/supported-regions) 约束；如在支持地区仍遇误判，联系 [Claude 支持](https://support.claude.com/en/articles/9015913-how-to-get-support)。

## 为什么 macOS「系统设置 → VPN」里没有 LabVPN？

- 能在系统设置 VPN 列表里出现的应用（如 Shadowrocket、ClashX Pro）使用的是
  **Network Extension（`NEPacketTunnelProvider`）**，由 Apple 授权 entitlement 并签名；
- LabVPN 使用**特权 helper 启动 mihomo TUN（utun）**实现全流量接管：功能上等同于 VPN，
  但 macOS 不会把这种 utun 显示为「VPN」服务（Clash Verge 等同类方案也一样）；
- macOS 没有公开的 CLI/plist 可以直接创建 VPN 服务：`networksetup` 只能创建 PPPoE/VLAN/bond，
  `scutil --nc` 只能管理已存在的 NE VPN 配置，不能创建。

如需在系统设置中出现 LabVPN，必须引入 Network Extension，尚在计划中（见 GitHub issue #7），
前置条件是 Apple Developer Program 与 Network Extension entitlement。

## 订阅导入报 HTTP 403 / AUTH_FAIL（IP 鉴权机场）

现象：导入订阅提示 `HTTP 403`，响应体类似 `{"error":"AUTH_FAIL，IP鉴权失败，请先登陆"}`；
同一链接在 Clash Verge 中正常。

原因：机场对订阅来源 IP 做了白名单，LabVPN 默认直连拉取导致被拒。

处理：在「并行配置 → 订阅 → 订阅拉取方式」选择：
- **自定义代理**：填本机代理端口（如 Clash Verge 默认 `7897`，可只填端口），或
- **系统代理**：若系统代理已开启（Clash Verge / Shadowrocket 等）。

选择「自动」时会依次尝试 直连 → 本机 mihomo → 系统代理 → 自定义代理。

通过代理拉取成功后，会自动改用本地缓存 provider，避免 mihomo 直连刷新再次 403。

## file:// 本地订阅导入失败

订阅地址支持标准 `file:///C:/Users/xxx/sub.yaml`（Windows）、`file://C:/...`、Unix
`file:///home/xxx/sub.yaml` 以及 `file://localhost/...`；空格/中文可写成 `%20` 形式。
若提示「路径不存在」，请确认路径与转义；格式错误会单独提示。

## 校园网置信度偏低

置信度 = 各信号（校内 IP 段 / 校园内网探针 / 复旦 Wi-Fi SSID）加权比例。

- 只要**任一确定性信号**命中（校内 IP、复旦 SSID、任一校园内网探针可达），置信度**至少 90%**。
- 若通过**路由器 NAT 上网**（本机 IP 是 192.168.x 等），IP 段信号不命中。确认绑定物理网卡的高权重内网探针仍可触发校内判定；绑卡不受支持时可使用手动覆盖。
- 如果置信度低且判定为校外：检查是否有第三方 TUN（Shadowrocket/Clash Verge）劫持流量；
  LabVPN 的探针会绑定物理网卡绕过 TUN，但建议测试时只保留一个 TUN。

# LabVPN 分流规则设计（特调规则）

> 规则由 `crates/labvpn-core/src/rules/mod.rs` **唯一生成**，前端只做展示与"自定义片段"编辑。
> 顺序即优先级；改动规则必须同步 `crates/labvpn-core/tests/generator_snapshot.rs` 快照。

## 1. 代理出口（proxies）

| 名称（常量） | 类型 | 来源 | 说明 |
|---|---|---|---|
| `🏫 校内 VPN` | `socks5` | 默认 `127.0.0.1:11080` | 单校出口或双校时的复旦出口 |
| `🏫 同济 VPN` | `socks5` | 默认 `127.0.0.1:11081` | 双校时独立的同济出口 |
| `🖥 SSH-<host>` | `ssh` | 用户第 3 页配置 | mihomo 原生 SSH 出站，TCP 转发；支持密码或私钥 |
| `DIRECT` / `REJECT` | 内置 | mihomo | 直连 / 阻断 |

## 2. 代理组（proxy-groups，拓扑固定）

| 组名 | 类型 | 成员 | 用途 |
|---|---|---|---|
| `🚀 代理` | select | `♻️ 自动选择` + 订阅节点 + `DIRECT` | 国外流量总出口 |
| `♻️ 自动选择` | url-test | 订阅节点（`use: [订阅]`） | 延迟自动择优，间隔 300s |
| `🎓 校内` | select | `DIRECT`、`🏫 校内 VPN`，双校时另有 `REJECT` | 受校园网检测控制 |
| `🎓 同济` | select | `🏫 同济 VPN`、`REJECT` | 双校时按同济的连接状态切换 |
| `🐧 SSH 转发` | select | `DIRECT`、`🖥 SSH-*`、`🚀 代理` | SSH 绑定目标出口 |
| `🛑 广告拦截` | select | `REJECT`、`DIRECT` | 广告规则命中处 |
| `🐟 漏网之鱼` | select | 有订阅时 `🚀 代理`、`DIRECT`；否则反过来 | `MATCH` 兜底。未收录流量默认走订阅 |

> 组切换通过 mihomo REST API（`PUT /proxies/:name`）热生效，**不重启核心**。

## 3. 默认规则顺序（智能分流预设）

```
 1  DOMAIN,<vpn-server-host>,DIRECT                 # VPN 控制连接直连，防环（必选）
 2  IP-CIDR,<vpn-server-ip>/32,DIRECT,no-resolve    # 若解析得到，双保险
 3  PROCESS-NAME,<fdu-connect 进程名>,DIRECT         # VPN 进程自身流量直连（mac/win/linux）
 4  PROCESS-NAME,<mihomo 进程名>,DIRECT
 5  IP-CIDR,127.0.0.0/8,DIRECT,no-resolve
 6  RULE-SET,LAN,DIRECT                             # 私有网段/本地保留
 7  IP-CIDR,10.0.0.0/8,🎓 校内,no-resolve            # ← 核心需求：内网 IP
 8  RULE-SET,FDUDomain,🎓 校内                       # 复旦域名
 9  <SSH 绑定规则（若配置）>                          # DOMAIN/IP-CIDR → 🐧 SSH 转发
10  RULE-SET,ADBlock,🛑 广告拦截                      # 若开启
11  RULE-SET,ProxyServices,🚀 代理                 # 内置 AI / 国外服务，无需等待下载
12  RULE-SET,MetaAnthropic / MetaOpenAI / MetaAi   # MetaCubeX AI 全集
13  DOMAIN-SUFFIX,cn + ChinaDomainFallback,DIRECT  # 国内域名
14  RULE-SET,MetaCn,DIRECT                          # MetaCubeX 国内域名
15  RULE-SET,MetaNotCn,🚀 代理                      # 非中国大陆域名
16  RULE-SET,MetaCnIp,DIRECT,no-resolve             # 国内 IP
17  MATCH,🐟 漏网之鱼                                # 未收录 → 订阅
```

设计要点：

1. **校内优先**：`10/8` 与复旦域名必须先于 CN 直连/订阅规则。
2. **防环三保险**：VPN 服务器域名/ IP 直连 + 进程名直连 + TUN `route-exclude-address`。
3. **no-resolve 节约 DNS**：纯 IP 规则不做反向解析。
4. **SSH 绑定**可插在 CN 之前（用户自定义优先级"最高/普通"两档）。
5. 规则集来源与更新见 §6。

### 3.1 按学校调整的校内规则

学校由 VPN 服务器地址判断（`labvpn-core/src/campus.rs`），没有单独的开关。上面第 6–8 条按学校替换，其余顺序不变：

| | 复旦（`fudan.edu.cn` 或留空） | 同济（`tongji.edu.cn`、`tongji.cn`） | 其他网关 |
|---|---|---|---|
| 网关下发的资源 | 不使用 | `RULE-SET,CampusGateway,🎓 校内` | 同左 |
| 共享地址例外 | 无 | `IP-CIDR,100.64.128.0/17,🎓 校内,no-resolve` | 无 |
| 局域网 | `RULE-SET,LAN,DIRECT` | 同左 | 同左 |
| 内置校内规则 | `FDUIP`、`FDUDomain` | `DOMAIN-SUFFIX,tongji.edu.cn`、`IP-CIDR,10.0.0.0/8` | 沿用复旦规则 |
| 登录域名直连 | 复旦统一身份认证等 | MotionPro 仅网关自身；备用的 aTrust 另加 `iam.tongji.edu.cn` | 仅网关自身 |

`CampusGateway` 是内联规则集，内容来自托管 aTrust 或 MotionPro 登录后网关下发的当前账号资源，因此每个人看到的条数可能不同：

- 校内服务器也会用 `192.168.0.0/16`、`172.16.0.0/12`，所以它排在 `LAN` 之前；本机所在子网仍然最先直连。
- 公共后缀（如 `edu.cn`）、回环、组播和 Fake-IP 网段不采用。网关要求代理全部流量时只保留私网，公网照常分流。
  同济的 MotionPro 网关就是这样，实际采用 `tongji.edu.cn` 与 `10.0.0.0/8`、`172.16.0.0/12`、`192.168.0.0/16`。
- 最多采用 4096 条。复用模式和 EasyConnect 拿不到这份资源，只用内置规则。缺少的域名在「高级 → 额外走校内的域名」补充；缺少的网段用自定义规则，如 `IP-CIDR,192.168.30.0/24,🎓 校内,no-resolve`，私有网段需勾选「自定义规则最高优先级」才能排到 `LAN` 之前。

同济服务器的接口前缀和内核直连路由均确认 `100.64.128.0/17`。该段位于 LAN 默认直连的 `100.64.0.0/10` 内，网关全量路由过滤后也不会保留它。因此智能、极简和严格预设在启用同济 VPN 时单独补充这条规则。高优先级手写规则、本机直连子网和网关下发的资源排在它前面。未收到网关资源时，这条内置规则仍然生效。

用随包的 mihomo v1.19.32 加载同济快照配置（`tests/fixtures/mihomo-tongji.yaml`）核对出口，采用 MotionPro 全量路由，本机在 `192.168.1.0/24`。边界样本使用回环模拟出口。

| 目标 | 命中规则 | 出口 |
|---|---|---|
| `vpn.tongji.cn` / `202.120.189.34`（网关） | 防环直连 | DIRECT |
| `www.tongji.edu.cn`、`iam.tongji.edu.cn`、公网 DNS 查不到的 `*.tongji.edu.cn` | `CampusGateway` | 🎓 校内 |
| `10.67.0.251`、`172.16.5.5`、`192.168.216.1` | `CampusGateway` | 🎓 校内 |
| `100.64.128.0`、`100.64.135.42`、`100.64.255.255` | `100.64.128.0/17` | 🎓 校内 |
| `100.64.127.255`、`100.65.0.0` | `LAN` | DIRECT |
| `partner.example.net`（解析到 `192.168.30.77`） | `CampusGateway` | 🎓 校内 |
| `192.168.1.50`（本机子网） | 本机子网 | DIRECT |
| `202.120.188.9`（学校的公网地址） | `MetaCnIp` | DIRECT |
| `www.fudan.edu.cn` | 国内域名 | DIRECT |
| `www.example.com` | 兜底 | 🚀 代理 |

18 个样本全部符合预期，除网关外，没有同济域名被发往公网 DNS。另用同一组规则通过同济隧道连接实机的 22 端口，核心日志确认命中 `100.64.128.0/17` 并收到 SSH 协议标识。配置中没有单机 /32 覆盖规则。

### 3.2 双校分流

智能、极简和严格预设保留防环和高优先级手写规则。复旦内置域名、同济主域和额外同济域名先匹配，再依次检查本机直连子网、同济网关资源、同济共享地址例外、LAN 和复旦内网。两校网关的真实 IP 都排除在 TUN 路由之外。默认复旦校内 DNS 仅用于复旦域名。全局代理和全部直连仍按单出口处理。

同济网关返回全量路由时，双校模式忽略整段 `10.0.0.0/8`、`172.16.0.0/12` 和 `192.168.0.0/16`。同济明确下发的更具体资源仍然生效。没有更具体信息时，`10.x` 默认给复旦，后两段走局域网。冲突可用高优先级单机规则指定。

macOS 桌面测试实例的「融合与规则」离线诊断结果如下。

| 目标 | 命中规则 | 出口 |
|---|---|---|
| `vpn.fudan.edu.cn`、`vpn.tongji.cn` | 网关防环 | DIRECT |
| `www.fudan.edu.cn` | FDUDomain | 🎓 校内 |
| `10.203.8.198` | FDUIP | 🎓 校内 |
| `agi.tongji.edu.cn` | DOMAIN-SUFFIX | 🎓 同济 |
| `100.64.135.42` | 100.64.128.0/17 | 🎓 同济 |
| `100.64.127.255`、`100.65.0.0` | LAN | DIRECT |

双校快照 `mihomo-dual.yaml` 同时覆盖两个 SOCKS5 出口、网关防环、同济细分网段和复旦域名。20 个回环模拟样本均命中预期出口。复用两条现有隧道的桌面实例通过同一个混合端口取得复旦官网 HTTP 200 和同济服务器的 SSH 协议标识。

## 4. 预设（Routing Preset）

| 预设 | 说明 | 与智能分流的差异 |
|---|---|---|
| `smart`（默认） | 智能分流 | 上文完整顺序 |
| `minimal` | 极简三出口 | 仅：校内 → `🎓 校内`，SSH → `🐧 SSH`，MATCH → `🚀 代理`（不做 CN 直连） |
| `strict` | 严格分流 | 开启广告拦截；CN 域名/IP 直连，其余全部代理；不含 SSH 分流 |
| `global` | 全局代理 | `mode: rule`，防环、局域网及本机直连子网先走 DIRECT，其余命中 `MATCH,🚀 代理` |
| `direct` | 全部直连 | `mode: direct`，仅用于排查 |

预设可被用户"另存为自定义"。

## 5. 自定义规则（高级）

在融合页/规则页以文本编辑，语法即 mihomo rules 语法，逐行一条：

```yaml
- DOMAIN,git.example.com,🚀 代理
- DOMAIN-SUFFIX,openai.com,🚀 代理
- IP-CIDR,192.168.10.0/24,DIRECT,no-resolve
- IP-CIDR6,2001:da8:8000::/33,🎓 校内,no-resolve
- PROCESS-NAME,ssh,🐧 SSH 转发
- GEOIP,JP,🚀 代理
```

校验规则（应用前执行，失败不落盘）：

1. 类型必须在白名单：`DOMAIN / DOMAIN-SUFFIX / DOMAIN-KEYWORD / IP-CIDR / IP-CIDR6 / GEOIP / GEOSITE / PROCESS-NAME / RULE-SET / MATCH`。
2. 目标必须是已存在的代理、代理组或内置策略。
3. `MATCH` 只能出现一次且必须在末尾（由系统补全）。
4. 自定义规则默认插入到「SSH 规则之后、CN 直连之前」；用户可勾选"最高优先级"插到 `10/8` 之前（谨慎）。
5. 单行 ≤ 512 字符，总条数 ≤ 500。

### 5.1 导入分流文件

打开「融合与规则 → 分流规则档案」，选 UTF-8 的 Shadowrocket `.conf`、`.list`、`.txt`、`.rules`，或带 `rules:` / `payload:` 的 Clash YAML。只处理规则，Shadowrocket 的 `select` 策略组只用来解析默认策略。未映射的自定义出口会列出并跳过；无策略的列表可指定 LabVPN 出口。`FINAL` / `MATCH` 采用第一条源兜底，替换最后的兜底目标；其后的源规则不导入。

「预览公开 lazy_group」从 [Johnshall](https://github.com/Johnshall/Shadowrocket-ADBlock-Rules-Forever) 取回公开配置（CC BY-SA 4.0）；引用的公开文本来自 [blackmatrix7](https://github.com/blackmatrix7/ios_rule_script) 和 [iab0x00](https://github.com/iab0x00/ProxyRules)。本仓库不打包或重新分发原规则数据；导入时转换为用户本机的离线快照。导入本地文件默认不联网，可勾选加载这些受支持的公开来源；其他地址、重定向、凭据和私有文件引用不会读取。更新时重新预览并替换档案。

策略组映射到 LabVPN 的订阅、直连、拦截、校内、SSH 出口，不保留 Shadowrocket 的单独节点选择、地区测速组、DNS、脚本、URL 重写和 MITM。`USER-AGENT`、`URL-REGEX`、逻辑表达式、`IP-ASN`（需要另一个数据文件）等会显示为跳过。规则上限 100,000 条，单次内容和转换结果分别限制为 3 MiB。

Clash YAML 规则引用 `school`（不区分大小写）时，映射到 LabVPN 的「校内」组。端口由「校内 VPN」页管理，不从 `proxies` 或 `mixed-port` 自动导入。校内启用「校内自动跳过 VPN」时，校内组仍按 LabVPN 的配置直连。

普通 `school` 规则只需要一个校内 SOCKS5 出站，不需要另开端口转发。仅在需把一个固定服务映射到本机时，才配置一条 TCP/UDP 转发：本机监听用回环地址（如 `127.0.0.1:9898` 或 `[::1]:9898`），远端用 `IPv4:端口`。这条转发只在托管模式写入 `[[port_forwarding]]`，监听端口与混合端口、控制端口、校内 SOCKS5 端口隔离。

导入档案排在普通手写规则之后、广告与国内外服务规则之前。「全局代理」和「全部直连」跳过手写规则及导入档案，切回分流预设后恢复。加入草稿并保存后，档案才会写入本地。「保存并重连」会更换会话，已有 SSH 和代理连接会中断。

「核心已核验」由 mihomo 的回环控制接口返回，不是配置预览。LabVPN 检查规则模式、导入规则在实时列表中的位置、策略及兜底，并逐个校验内联集合的条数和内容。档案与当前会话不同、规则被禁用、模式或接口不可用时不会显示完整生效。命中次数来自运行中的导入规则，不含共享的 `MATCH` 计数；它不是远端看到的公网 IP，也不证明每个请求走了同一条出口。

## 6. 规则数据源（`resources/rules/`）

| 文件 | 内容 | 来源 | 更新 |
|---|---|---|---|
| `fdu-domain.yaml` | `DOMAIN-SUFFIX,fudan.edu.cn` / `fducslg.com` / `fduhole.com` / `fudan.sh.cn` 等 | [fdu-netrules](https://github.com/AkiraSalvare/fdu-netrules) + 官方域名核对 | `npm run sync:rules` 同步 |
| `fdu-ip.yaml` | `IP-CIDR,10.0.0.0/8` | fdu-netrules | 同上 |
| `CampusGateway`（内联，无文件） | 网关下发的域名与 IPv4 网段 | 非复旦网关的托管 aTrust / MotionPro 登录结果 | 每次登录 |
| 同济共享地址（内置单条） | `100.64.128.0/17` | 校内主机的 IPv4 接口与路由表实测 | 在 `rules/mod.rs` 维护，变更时复核子网边界与配置快照 |
| `lan.yaml` | 私有/保留网段 | 内置 | 手工 |
| `china-domain-fallback.yaml` | 常见国内域名（离线兜底） | 手工维护 | 随版本 |
| `proxy-services.yaml` | 必须走订阅的 AI / 开发 / 通讯后缀 | 按 [MetaCubeX/meta-rules-dat](https://github.com/MetaCubeX/meta-rules-dat) 的 AI 与国外服务归并 | 随版本 |
| `adblock.yaml` | 广告域名 | ACL4SSR BanAD | 同步脚本 |

> 「全面分流」默认开启，不再依赖约 20MB 的 `geosite.dat` / `geoip.dat`。生成器预制这些 mihomo rule-provider（`format: mrs`，每天从 jsDelivr 的 `testingcf` 镜像更新，下载走 DIRECT）：
>
> | 规则集 | 上游 | 出口 |
> |---|---|---|
> | `MetaAnthropic` / `MetaOpenAI` / `MetaAi` | `geosite/anthropic`、`openai`、`category-ai-!cn` | 🚀 代理 |
> | `MetaCn` | `geosite/cn` | DIRECT |
> | `MetaNotCn` | `geosite/geolocation-!cn` | 🚀 代理 |
> | `MetaCnIp` | `geoip/cn` | DIRECT, no-resolve |
> | `MetaAds` | `geosite/category-ads-all` | 🛑 广告拦截（仅广告拦截或严格预设） |
>
> 顺序按 [机场世界对规则顺序的说明](https://jichangl.world/knowledge/rule-sets/) 和 [Clash 分流规则生成器](https://clashv.com/tools/rules/)：具体服务域名在国内规则之前，国内 IP 在域名之后，`MATCH` 兜底走代理。内置 `ProxyServices` 在远程集合下载完成前就生效。
>
> 本地补充域名（上游未覆盖）在 `scripts/sync-rules.mjs` 的 `EXTRA_DOMAINS` 维护，目前为
> `fdu.edu.cn`、`fudanpress.com`、`fudan.sh.cn`（`yjsxktest.fudan.sh.cn`，研究生选课/课表备用站）。

## 6.1 校内 VPN 侧的路由（fdu-connect `proxy_all`）

命中 `RULE-SET,FDUDomain` / `FDUIP` / 额外校内域名的流量统一交给 `🏫 校内 VPN`（fdu-connect SOCKS5）。
fdu-connect 默认还会按 RVPN 自己的域名/网段规则决定“隧道 or 直连”；未被收录的目标（如旦挞解析到
公网 CDN 的 `static.fduhole.com`）会被判为直连，随后又被 TUN 抓回并按校内 DNS 解析（离校不可达）→ 请求失败。

因此生成的 `fdu-connect` 配置默认 `proxy_all = true`（「校内 VPN → 高级 → 校园 VPN 默认路由」可关闭）：
交给校内 VPN 的流量全部由 RVPN 隧道承载。该开关只影响 fdu-connect 内部的二次分流，不改变 mihomo 规则顺序。

> **慢握手宽限**：捆绑的 fdu-connect 带慢握手补丁（见
> [`scripts/fdu-connect.patch`](../scripts/fdu-connect.patch)）。mihomo 对 SOCKS5
> 拨号只等 5s，而 RVPN 用户态栈的 TCP 握手在丢包时可能超过 10s；补丁版在 2s 后先回
> SOCKS5 成功，然后分段握手（每次 4s，失败即换新连接重试，总预算 20s），并把 gVisor 的
> SYN 重传下限从 1s 降到 500ms。因此日志里不会再出现成片的
> `dial 🎓 校内 ... context deadline exceeded`（短时抖动会被吸收，真失败也只是连接被关闭）。

## 6.2 旦挞（DanXi / Danta）访问的域名（核对记录）

| 域名 | 用途 | 公网解析 | 分流结果 |
|---|---|---|---|
| `www` / `forum` / `api` / `auth` / `danke` / `image`.fduhole.com | 旦挞账号、茶楼、课评、图片 | 校内 DNS → `10.107.13.152`（内网） | `FDUDomain` → `🎓 校内` ✅ |
| `static` / `danxi-static`.fduhole.com | 静态资源（Cloudflare Pages） | `172.66.x.x`（公网） | `FDUDomain` → `🎓 校内`，依赖 6.1 的默认路由 ✅ |
| `danxi.fduhole.com` | 官网、条款 | GitHub Pages（公网） | `FDUDomain` → `🎓 校内` ✅ |
| `webvpn.fudan.edu.cn` | 校外访问内网（旦挞“自动使用 WebVPN 代理”） | `175.186.248.x`（公网） | `FDUDomain` → `🎓 校内` ✅ |
| `my` / `ehall` / `ecard` / `fdjwgl` / `zlapp` / `mlibrary` / `id` / `uis` / `fdtyjw` / `yzsfwapp`.fudan.edu.cn | 校园卡、教务、空教室、电费、校车、刷锻、成绩 | 内网 / 复旦公网段 | `FDUDomain` → `🎓 校内` ✅ |
| `10.64.130.6` | 空教室查询（仅内网） | 内网 IP | `RULE-SET,FDUIP`（10/8）→ `🎓 校内` ✅ |
| `yjsxktest.fudan.sh.cn` | 研究生选课/课表备用站 | 公网 NXDOMAIN（校内可见） | `FDUDomain`（新增 `fudan.sh.cn`）→ `🎓 校内` ✅ |

> 结论：旦挞的“社区/校园”功能依赖复旦内网（`*.fduhole.com` 的 API 走 `10.107.13.152`），
> 因此**必须**有校内 VPN 或 WebVPN；它并不需要“默认路由到校园 VPN”整体改道，
> 只需要 6.1 的 `proxy_all` 让 RVPN 未收录的公网资源域也能走隧道。

## 7. DNS 设计（fake-ip）

```yaml
dns:
  enable: true
  ipv6: false
  enhanced-mode: fake-ip
  fake-ip-range: 198.18.0.1/16
  fake-ip-filter:            # 必须真实 IP 的域名（校内域名**不**在此列）
    - '*.lan'
    - '*.local'
    - '+.localhost'
  nameserver: [223.5.5.5, 119.29.29.29]
  proxy-server-nameserver: [223.5.5.5]   # 订阅/SSH 服务器域名直连解析
  nameserver-policy:
    '+.fudan.edu.cn': [202.120.224.26]   # 校内 DNS（仅校内可用，失败回退）
    '+.fducslg.com': [202.120.224.26]
```

- 校内域名规则命中在 DNS 之前（DOMAIN 规则），因此离校时域名会透传给 FDU SOCKS，由其校内 DNS 解析，无需本地可达。
- 校内域名**保持 fake-ip**：在校内时连接回到 mihomo 后由 `nameserver-policy` 用校内 DNS 解析；离校时由 fdu-connect 解析，两条路径都可用。
- `nameserver-policy` 仅在需要本地真实解析（如 DIRECT 直连校内）时生效。
- 同济没有内置校内 DNS：`+.tongji.edu.cn` 不写入策略，域名由 VPN 网关在隧道内解析；手动填写校内 DNS 后才会加入。
- 若用户手工切换"直连模式"，DNS 同步回退为系统解析。

## 8. TUN 配置（TUN 模式）

```yaml
tun:
  enable: true
  stack: mixed            # 三个平台的默认值；Windows 上被防火墙挡住时自动改用 gvisor
  auto-route: true
  auto-detect-interface: true
  dns-hijack: [any:53, tcp://any:53]
  route-exclude-address:
    - 202.120.224.58/32   # VPN 服务器，防环
  mtu: 1500
  strict-route: false     # Windows 下如遇路由冲突开启
```

## 9. 规则命中测试

「分流诊断」接受域名、IP、网址或带端口的地址。默认端口为 443，HTTP 网址默认为 80。输入网址时只取主机和端口。

- **预计出口**由 `matcher.rs` 按已保存的配置、内置规则集和内联规则逐条匹配。远程规则集、进程和实时 DNS 结果可能改变走向。
- **实际走向**来自一次经混合代理端口发起的 CONNECT。应用用源地址和端口从 `/connections` 核对完整链路，短连接和失败原因可从核心日志补充。最多等待 7 秒。界面比较的是规则指向的第一个组或出口。
- **实时命中**在页面可见时每 2 秒读取当前连接。同一目标、规则和链路的流量与连接数相加，按最近建立连接的时间排序。可按目标、规则或节点筛选，最多显示前 200 行。

2026-12-26 在 macOS 桌面测试实例的规则页选「全局代理」，通过本机 HTTP 订阅固定 SOCKS5 节点「本地测试」。以下三个域名都在该节点收到了请求。回环地址另行核对，命中 `127.0.0.0/8` 直连。

| 规则页输入 | 预计出口 | 实际规则和链路 |
|---|---|---|
| `www.baidu.com` | 🚀 代理 | MATCH → 🚀 代理 → 本地测试 |
| `agi.tongji.edu.cn` | 🚀 代理 | MATCH → 🚀 代理 → 本地测试 |
| `www.example.com` | 🚀 代理 | MATCH → 🚀 代理 → 本地测试 |

切回智能分流并连接模拟同济网关后，`agi.tongji.edu.cn:80` 命中 `CampusGateway`，走向为 🎓 校内 → 🏫 校内 VPN。

在同济测试实例的「分流诊断」中离线核对共享地址规则。网关 `vpn.tongji.cn` 和 `www.baidu.com` 直连，`agi.tongji.edu.cn` 走校内。`100.64.135.42` 命中校内 /17，两侧的 `100.64.127.255` 与 `100.65.0.0` 均命中 LAN 直连。

## 10. 可扩展性约定

- 新增规则集 = 新增 `resources/rules/*.yaml` + 在 `rules::providers()` 注册 + 文档登记。
- 新增预设 = 实现 `preset::Preset` 并注册到 `PRESETS`，前端从同一 API 拉取（不硬编码）。
- 规则生成器保持纯函数：`build(config, ctx) -> RulePlan`，其中 `RulePlan { groups, providers, rules, warnings }` 可单独快照测试。

## 代理节点选择策略

国外流量最终出口为 `🚀 代理` 组，其节点策略由「融合」页的**国外节点选择**配置决定：

| 模式 | mihomo 生成方式 | 行为 |
|---|---|---|
| 自动（默认） | `♻️ 自动选择` 组为 `url-test`，成员为订阅 provider | 按配置的 **测速 URL / 间隔 / 容差** 自动选延迟最低节点并定时切换（mihomo 内置定时器，不需要 App 轮询） |
| 手动 | `🚀 代理` 组为 `select`，成员仅 provider；App 启动后调用 REST API 固定用户指定节点 | 固定使用所选节点；修改节点时热切换（`PUT /proxies/🚀 代理`），无需重启核心 |

- 测速 URL 默认 `http://www.gstatic.com/generate_204`，间隔默认 300s（允许 30–3600s），容差 50ms。
- 手动模式下节点列表来自本地订阅缓存（`profiles/profile.yaml` 的 `proxies`）。
- 策略修改（模式/URL/间隔/容差）会重新生成配置并重启核心；仅切换手动节点为热切换。

## 国内直连与兜底策略

规则顺序（在自定义规则、校内和 SSH 之后）：

1. 内置 `ProxyServices` → 🚀 代理（Claude、ChatGPT、Google、GitHub 等，离线即生效）
2. `MetaAnthropic` / `MetaOpenAI` / `MetaAi` → 🚀 代理
3. `DOMAIN-SUFFIX,cn` 与 `ChinaDomainFallback`、`MetaCn` → DIRECT
4. `MetaNotCn` → 🚀 代理
5. `MetaCnIp` → DIRECT（no-resolve）
6. `MATCH,🐟 漏网之鱼`

有订阅时，**🐟 漏网之鱼 的默认出口是 🚀 代理**（仍可手动改成直连）。国内站点靠前面的域名和 IP 规则直连；还没被规则集收录的国外服务不会直连出去。未配置订阅时，兜底仍是直连。

> mihomo 的 `mode: global` 会忽略规则，内置 `GLOBAL` 组默认选中直连。LabVPN 的「全局代理」通过规则指定 `🚀 代理`，使用前请导入订阅，并检查该组当前选中的出口。

## 校园网判定与直连

1. **Ping 校内网关**（默认 `10.134.140.1`）：ping 通 ⇒ 置信度 **100%**，判定在校内；
   自动跳过 fdu-connect（不建立 RVPN），`🎓 校内` 组切到 `DIRECT`，10/8 与复旦域名/IP 全部直连。
2. 否则按校内 IP 段 / 校园内网探针 / 复旦 Wi-Fi 综合评分（强证据保底 90%）。
3. 判断为校内且开启「校内自动跳过 VPN」时，即使 RVPN 已配置也不会启动/会主动停止。

## TUN 双栈路由接管说明

- 开启 TUN 模式时，生成器默认同时为虚拟网卡写入 IPv6 本地点对点网段（`inet6-address: ["fdfe:dcba:9876::1/126"]`），由 `mihomo` 在 `utun` 侧接管系统 IPv6 默认路由与 IPv6 DNS 查询，防止双栈 Wi-Fi/校园网环境下流量绕过 `utun` 直出；同时保留基于 `route-exclude-address` 的代理服务器与校园隧道防环排除列表。

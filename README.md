# LabVPN

[English](README_en.md) | 简体中文

> 复旦 / 同济校园网 · 机场订阅 · 公网 SSH —— 一个客户端，自动分流。

[![CI](https://github.com/echo-edai/LabVPN-client/actions/workflows/ci.yml/badge.svg)](https://github.com/echo-edai/LabVPN-client/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/echo-edai/LabVPN-client?color=8b5cf6)](https://github.com/echo-edai/LabVPN-client/releases/latest)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
[![Platform](https://img.shields.io/badge/platform-macOS%20%7C%20Windows%20%7C%20Linux-1f6feb)](#平台支持)

LabVPN 把订阅节点、校内 VPN 和公网 SSH 中转整合进一个桌面客户端。
**三项并行配置、一处融合、一套特调分流规则、一个网络看板**。校内 VPN 支持**复旦大学**（aTrust 浏览器登录）与**同济大学**（MotionPro 账号密码登录）。
基于 Tauri 2 与 mihomo（Clash.Meta），支持 macOS / Windows / Ubuntu / AlmaLinux，内置 fdu-connect，安装即用。

> **声明（请先阅读）**：本项目仅供学习交流与技术研究使用，**不提供、不分享任何 VPN / 机场订阅、账号或代理服务**。
> 使用者需自行准备合法的校园网账号与自己购买/自有的订阅；请遵守学校网络规定与当地法律法规。欢迎 Fork、Issue、PR，一起完善对各校同学的支持。

**v0.5.0** 重排了整个界面：第一次打开跟着三步向导走，之后点一下就能连接。「节点」页可以查看订阅里的全部节点并一键测速。断开时关闭所有后台程序，并修复了断开后再连接报错的问题。详见[更新说明](docs/RELEASE-v0.5.0.md)。

两所学校都用的同学，在「校园网」选「两个都要」，分别登录后按学校域名和网段自动分流。参见[用户指南](docs/USER_GUIDE.md#校园网)。

## 下载

👉 **[下载最新版本](https://github.com/echo-edai/LabVPN-client/releases/latest)**，安装包已内置 mihomo 与 fdu-connect。
当前未配置 Apple/Windows 签名证书，安装时请按下方提示放行：

| 平台 | 文件（`X.Y.Z` 为版本号） |
|---|---|
| macOS Apple 芯片 / Intel | `LabVPN_X.Y.Z_aarch64.dmg` / `LabVPN_X.Y.Z_x64.dmg` |
| Windows 10/11 x64 | `LabVPN_X.Y.Z_x64-setup.exe` / `LabVPN_X.Y.Z_x64_en-US.msi` |
| Ubuntu 22.04+ | `LabVPN_X.Y.Z_amd64.deb` / `LabVPN_X.Y.Z_amd64.AppImage` |
| AlmaLinux 9+ | `LabVPN-X.Y.Z-1.x86_64.rpm` |

- macOS 使用 **ad-hoc 签名**（未做 Apple 公证）：首次打开请右键 → 打开（或 系统设置 → 隐私与安全性 → 仍要打开）。
  若仍提示异常，可执行 `xattr -dr com.apple.quarantine /Applications/LabVPN.app`。
- Windows 未签名：SmartScreen 提示时选择「仍要运行」。
- 配置签名证书后（见 [BUILD.md §4.1](docs/BUILD.md#41-签名与公证)），Release 会自动签名并公证，实现下载即安装。

## 界面预览

![首页](docs/screenshots/v0.5.0/home-light.png)

| 第一次打开 | 节点与测速 |
|---|---|
| ![三步向导](docs/screenshots/v0.5.0/wizard.png) | ![节点与测速](docs/screenshots/v0.5.0/nodes-light.png) |
| **校园网** | **深色** |
| ![校园网](docs/screenshots/v0.5.0/campus.png) | ![深色首页](docs/screenshots/v0.5.0/home-dark.png) |

更多截图见 [`docs/screenshots/`](docs/screenshots/)。

## 功能

- **自动分流（一套特调规则）**
  - 校内资源 → 校内 VPN（fdu-connect）
    - 复旦：`10.0.0.0/8` 与 `*.fudan.edu.cn`
    - 同济：`*.tongji.edu.cn` 与校内服务器使用的私网地址（`10.x`、`172.16–31.x`、`192.168.x`，本机所在子网除外）
  - 中国大陆域名/IP → 直连
  - 国外域名/IP → 订阅节点（自动择优 / 手动选择）
  - 自定义域名/IP → 公网 SSH 出站
  - 广告拦截、局域网/本机直连、防环（VPN 服务器直连）
- **校内网络检测**：优先 **Ping 校内网关**（复旦默认 `10.134.140.1`，可自定义）——ping 通即判定在校内，
  **自动跳过 VPN、校内流量全部直连**；辅以本机 IP 段、内网探针（绑定物理网卡绕过第三方 TUN）、
  Wi-Fi SSID。同济没有内置探测目标，默认始终连接 VPN，可自行填写。
- **三项并行配置**（可任意组合启用，不是强制步骤）
  1. **订阅**支持 Clash / mihomo YAML、逐行分享链接和 Base64 订阅，可保存多条地址并一键切换。
  2. **校内 VPN**：复旦在弹出的窗口完成统一身份认证（aTrust），会话加密存本机，有效期内重连不再弹窗；
     同济填写统一身份认证的账号和密码（MotionPro，学校官方 VPN 的登录方式）；
     也支持旧版 EasyConnect 账号密码，或复用本机已有的 SOCKS5 服务；
  3. **SSH 转发**：公网 IP + 端口 + 认证方式，绑定需要走 SSH 的域名/CIDR。
- **节点查看与测速**：列出当前订阅的全部节点，连接前后都能一次测完，按延迟排序并标出连不上的节点。
  可以自动选最低延迟，也可以固定某个节点（热切换）；测速 URL / 间隔 / 容差可自定义，
  自动模式由 mihomo `url-test` 定时切换。
- **断开即关闭后台**：断开或退出时关闭 mihomo、fdu-connect 等全部进程并确认退出；上次异常退出留下的进程在下次启动时清理。
  macOS / Linux 的系统服务保留待命，不处理流量。
- **应用内更新检查**：启动后自动检查 GitHub Release（可关闭），发现新版本时侧边栏显示版本徽标，
  弹窗展示更新说明，可直接下载并打开对应平台的安装包；只比对版本号，不上传本地信息。
- **「高级 → 分流规则」**可预览 mihomo 配置、编辑自定义规则和导入 Shadowrocket / Clash 规则文件。分流诊断可对照预计出口和实际链路，实时命中表支持按目标、规则或节点筛选。
- **托盘菜单**可查看核心和校内 VPN 状态，连接、取消、断开、切换节点或打开设置。
- **网络看板**：本机存储与分析
  - 分流流量（校内 / 海外 / 直连 / SSH / 其他）24h / 7d / 30d 趋势；
  - 直连出口 IP 与代理出口 IP（含节点）定时采样、校园网状态时间线；
  - **AI 平台出站记录**：按域名记录 ChatGPT/Claude/Gemini 等平台的连接实际走了哪个出口与节点；
    支持自定义平台域名。
  - 数据仅存本机 `stats/`（默认保留 90 天），不上传云端。
- **兜底**：有订阅时 `🐟 漏网之鱼` 默认走订阅，避免未收录的国外服务直连。
- **TUN 全流量 + 系统代理双模式**：TUN 由提权的 helper 运行，不可用时自动降级为系统代理。
- **界面**支持 6 套配色、浅色 / 深色 / 跟随系统和中英双语，修改即时保存。
- **跨平台**：macOS（ARM/Intel）、Windows 10/11、Ubuntu 22.04+、AlmaLinux 9+。
- **可扩展**：纯逻辑核心库（`labvpn-core`）、数据驱动的规则/预设、平台 trait。

## 架构

```
┌─ LabVPN 桌面应用（Tauri 2）─────────────────────────────┐
│  React UI ⇄ Tauri IPC ⇄ Rust services                    │
│                    ├─ labvpn-core  纯逻辑：配置/规则/生成  │
│                    └─ platform trait：系统代理/提权/自启   │
└──────────┬──────────────────────┬───────────────────────┘
           │ 子进程                │ helper IPC（TUN 模式）
     ┌─────▼─────┐          ┌─────▼──────────┐
     │  mihomo   │          │ labvpn-helper  │
     │ 分流核心  │          │ root/admin     │
     └─────┬─────┘          └────────────────┘
           │ socks5
     ┌─────▼─────────┐
     │  fdu-connect  │  校内 VPN（独立进程，AGPL-3.0）
     └───────────────┘
```

详见 [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md)、[`docs/RULES.md`](docs/RULES.md)。

## 平台支持

| 平台 | 安装包 | TUN | 备注 |
|---|---|---|---|
| macOS 12+ | `.dmg` | LaunchDaemon helper（一次授权） | Apple Silicon / Intel；TUN 全流量但不在「系统设置 → VPN」显示（NE 需 Apple 证书，见 issue #7） |
| Windows 10/11 | `.msi` / `.exe` | 不装服务；断开即关闭，每次重新连接时授权一次（UAC） | x64 |
| Ubuntu 22.04+ | `.deb` / `.AppImage` | systemd helper | 需 `webkit2gtk-4.1` |
| AlmaLinux 9+ | `.rpm` | systemd helper | 需 `webkit2gtk-4.1`（AppStream） |

## 快速开始（开发）

前置：Rust stable、Node.js 20+、Go 1.25.6+，以及平台 WebView 依赖。

```bash
# 1. 安装前端依赖
cd apps/desktop && npm install

# 2. 准备 sidecar（下载 mihomo；用 Go 编译内置 fdu-connect）
npm run sidecars

# 3. 开发模式（Vite + Tauri）
npm run dev

# 4. 纯逻辑单测
cargo test -p labvpn-core
```

构建与打包细节见 [`docs/BUILD.md`](docs/BUILD.md)；用户使用说明见
[`docs/USER_GUIDE.md`](docs/USER_GUIDE.md)。

## 仓库结构

```
├── demand.md / AGENT.md        # 需求（精简）与 Agent 开发指南
├── docs/                       # 架构、规则、构建、用户、排障
├── apps/desktop/               # Tauri 应用（React UI + Rust 应用层）
├── crates/labvpn-core/         # 纯逻辑核心（可单测、无 Tauri 依赖）
├── crates/labvpn-helper/       # 特权 helper（TUN 模式）
├── resources/rules/            # 内置分流规则数据（复旦/局域网/广告/国内兜底）；同济规则由代码生成
├── scripts/                    # sidecar 获取、规则同步、构建、图标生成
└── .github/workflows/          # CI 与三平台发布
```

## 开发状态

| 模块 | 状态 |
|---|---|
| 核心库（配置/规则/生成器/订阅/探测） | ✅ 单元测试覆盖，生成的配置用随包 mihomo 核对命中结果 |
| Tauri 应用层（命令/服务/编排/托盘/网络分析） | ✅ `cargo clippy -D warnings` 零警告 |
| 并行配置 + 融合页 + 网络看板 UI | ✅ 6 套主题、深浅色、中英双语 |
| TUN 特权 helper | ✅ 回环 IPC + 令牌；macOS/Linux 安装服务，Windows 按需提权；失败自动降级 |
| 三平台 CI / 打包脚本 | ✅ 每次发布构建四平台安装包（签名与公证需配置证书密钥） |

## 路线图

- [x] 需求与架构设计、开源选型（mihomo + fdu-connect + Tauri）
- [x] 核心库：配置模型、规则引擎、mihomo 生成器、订阅解析、校园网探测
- [x] 三页配置向导与融合页 UI（含自定义规则）
- [x] 规则命中实时诊断、托盘菜单与快捷操作
- [x] TUN 特权 helper 与三平台安装/降级
- [x] CI 与三平台打包工作流
- [x] 内置 fdu-connect、Ping 校内判定、并行配置、节点选择策略、网络看板、AI 平台出站记录
- [x] 历史脱敏（个人环境数据已从全部 git 历史移除）
- [x] aTrust 浏览器登录：复旦（v0.2.0）
- [x] 同济大学 VPN：MotionPro 账号密码登录
- [x] 文档截图与小红书图片更新
- [ ] 正式签名与公证发布（需要证书）
- [x] 分享链接 / Base64 订阅转换（SS、SSR、VMess、VLESS、Trojan、Hysteria 2）
- [ ] macOS「系统设置 → VPN」中显示（Network Extension，需要 Apple 证书）

## 安全与隐私

- **不上传任何账号数据**：校园网账号/密码、登录会话、TOTP、SSH 凭据只保存在本机。
- 凭据使用 **AES-256-GCM + 机器绑定密钥**加密存储（文件 0600），不落明文配置。
- 运行时含密码的临时配置文件在核心启动完成读取后**立即覆盖销毁**，不在磁盘留存。
- 日志与诊断文件自动遮盖订阅令牌、密码、学号等内容，诊断文件不含正常访问的记录。
- App 内置 fdu-connect（AGPL-3.0）与 mihomo（GPL-3.0），独立进程运行。
  fdu-connect 在固定的上游版本上应用了 [`scripts/fdu-connect.patch`](scripts/fdu-connect.patch)
  （桌面登录、同济使用的 MotionPro 协议、慢握手宽限、资源下发），修改后的完整源码随每个 Release 提供；许可证随 App 提供。

## 合规与免责

- 本项目仅供个人学习与校园网便利使用；请遵守所在学校的网络使用规定与当地法律法规。
- fdu-connect（AGPL-3.0，含本地补丁）与 mihomo（GPL-3.0）以**独立进程**打包；详见 [`NOTICE`](NOTICE)。
- 非官方项目，与复旦大学、同济大学、深信服科技、Array Networks 无隶属关系。

## License

[MIT](LICENSE)

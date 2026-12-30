# LabVPN

> Fudan / Tongji campus network · subscription · SSH — one client with automatic traffic splitting.

[中文](README.md) | English

[![CI](https://github.com/echo-edai/LabVPN-client/actions/workflows/ci.yml/badge.svg)](https://github.com/echo-edai/LabVPN-client/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/echo-edai/LabVPN-client?color=8b5cf6)](https://github.com/echo-edai/LabVPN-client/releases/latest)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

LabVPN combines subscription nodes, campus VPN and SSH forwarding in one desktop app.
Configure each service separately, then use the routing rules and network dashboard to track where traffic goes.
The campus VPN supports **Fudan University** (aTrust browser sign-in) and **Tongji University** (MotionPro, account and password).

**LabVPN v0.5.0** has a new interface: a three-step setup on first launch, then one button to connect. The **Nodes** page lists every node in your subscription and tests them all at once. Disconnecting now closes every background process, so reconnecting starts clean. See the [release notes](docs/RELEASE-v0.5.0.md) (Chinese).

To use both schools, choose **Both** on the Campus page. Each school has its own sign-in. Tongji domains and `100.64.128.0/17` use Tongji. Other `10.x` destinations default to Fudan unless a more specific rule applies.

Built with Tauri 2 + mihomo (Clash.Meta), for macOS / Windows / Ubuntu / AlmaLinux. **fdu-connect is bundled.**

> **Disclaimer**: This project is for learning, exchange and technical research only.
> It does **not** provide, share or sell any VPN / proxy subscription, account or service.
> You must use your own lawful campus account and your own subscription, and comply with
> university network policies and local laws. Welcome to fork, open issues and contribute.

## Download

👉 **[Download the latest release](https://github.com/echo-edai/LabVPN-client/releases/latest)**
(not notarized or signed; macOS: right-click → Open, Windows: SmartScreen → Run anyway):

| Platform | File (`X.Y.Z` is the version) |
|---|---|
| macOS Apple silicon / Intel | `LabVPN_X.Y.Z_aarch64.dmg` / `LabVPN_X.Y.Z_x64.dmg` |
| Windows 10/11 x64 | `LabVPN_X.Y.Z_x64-setup.exe` / `LabVPN_X.Y.Z_x64_en-US.msi` |
| Ubuntu 22.04+ | `LabVPN_X.Y.Z_amd64.deb` / `LabVPN_X.Y.Z_amd64.AppImage` |
| AlmaLinux 9+ | `LabVPN-X.Y.Z-1.x86_64.rpm` |

## Features

- **Three independent configs** (enable any combination, no forced wizard steps):
  subscriptions / campus VPN (built-in fdu-connect) / SSH forwarding.
- **Campus VPN**: pick your school. For Fudan, finish the single sign-on in the window that opens (aTrust); the
  session is stored encrypted on your device, so reconnecting shows no window until it expires. For Tongji, enter
  your unified identity account and password (MotionPro, the school's official VPN). Legacy EasyConnect accounts
  and an existing local SOCKS5 service also work.
- **Automatic split routing**: campus resources → campus VPN (Fudan: `10.0.0.0/8` + Fudan domains; Tongji:
  `*.tongji.edu.cn` + private addresses outside your own subnet); China domains/IP → direct;
  `geolocation-!cn` → subscription proxy; custom targets → SSH; the fallback `🐟` uses the subscription
  when there is one.
- **Campus auto-detection**: pings a campus gateway (`10.134.140.1` for Fudan, editable) — on success it
  skips the VPN and connects to campus resources directly; interface-bound probes bypass third-party TUNs.
  Tongji has no built-in probe target, so the VPN always connects unless you add one.
- **Node list and latency test**: see every node in the current subscription and test them all, connected or not.
  Pin one (hot-switch) or let LabVPN pick the lowest latency with a custom test URL / interval / tolerance
  (mihomo `url-test`).
- **Clean disconnect**: disconnecting or quitting closes mihomo, fdu-connect and every other process LabVPN started,
  and waits for them to exit. Leftovers from a crash are cleaned up at the next launch.
- **Tray menu** shows the core and campus VPN status. Connect, cancel, disconnect, switch nodes or open settings.
- **Subscriptions** accept Clash / mihomo YAML, line-separated links and Base64 lists via HTTP, HTTPS or local files.
  LabVPN converts SS, SSR, VMess, VLESS, Trojan and Hysteria 2 links locally. Click Refresh to update the cached nodes.
- **Routing diagnostics** compare the predicted route with a live connection. Filter the active connections
  table by destination, rule or node. [Dark example](docs/screenshots/live-routes-dark.png) · [Light example](docs/screenshots/live-routes-light.png)
- **Network dashboard**: local traffic history by category (24h/7d/30d), direct/proxy egress IP,
  campus timeline, and **AI platform egress records** (which exit and node each platform's connections used).
  Data is stored only on your machine (`stats/`, 90-day retention by default).
- **TUN or system proxy**: a privileged helper runs full-traffic TUN, with graceful fallback. macOS and Linux
  install it once as a service; Windows asks for administrator approval each time you connect after disconnecting.
- **Interface** supports six themes in light, dark or system mode, in Chinese and English.
- **Security**: credentials encrypted at rest (AES-256-GCM + machine-bound key, 0600);
  temporary config files containing secrets are overwritten and deleted right after the core starts;
  logs/diagnostics are redacted; nothing is uploaded to the cloud.

## Screenshots

![LabVPN home](docs/screenshots/v0.5.0/home-en.png)

More in [docs/screenshots/](docs/screenshots/).

## Development quick start

Requires Rust stable, Node.js 20+, Go 1.25.6+, and platform WebView dependencies.

```bash
cd apps/desktop
npm install
npm run sidecars   # fetch mihomo and build the bundled fdu-connect
npm run dev        # Tauri dev (Vite + Rust)

# logic tests
cd ../.. && cargo test -p labvpn-core
```

Docs: [ARCHITECTURE](docs/ARCHITECTURE.md), [RULES](docs/RULES.md), [BUILD](docs/BUILD.md),
[USER GUIDE (zh)](docs/USER_GUIDE.md), [TROUBLESHOOTING](docs/TROUBLESHOOTING.md),
[NOTICE](NOTICE).

## License

[MIT](LICENSE). Bundled sidecars: mihomo (GPL-3.0), fdu-connect (AGPL-3.0) — see [NOTICE](NOTICE);
corresponding source archives are attached to releases. This is an unofficial project, not affiliated with
Fudan University, Tongji University, Sangfor or Array Networks.

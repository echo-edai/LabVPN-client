# LabVPN v0.3.2

## 同济校内服务器访问修复

同济大学的 `100.64.128.0/17` 现在优先走校内出口，解决该网段的 SSH 等连接被通用局域网规则误判为直连的问题。智能分流、极简模式和严格分流均生效，复旦和其他网关的分流保持原样。

## 使用方法

1. 从托盘退出旧版后安装更新。使用 TUN 的 macOS 与 Linux 用户可在断开时到「设置 → 特权服务」更新服务。
2. 在「校内 VPN」选择同济大学并连接。在终端直接运行 SSH 需要 TUN 接管流量，系统代理模式请给 SSH 指定 SOCKS5 代理。
3. 在「融合与规则」输入目标地址，确认命中校内规则。「Ping 判定目标」用于判断是否已在校内，可留空。系统 ping 的 ICMP 回显不经 SOCKS5 转发。

macOS 请按处理器选择 Apple Silicon 或 Intel 安装包。ad-hoc 签名未经过 Apple 公证。

[用户指南](https://github.com/echo-edai/LabVPN-client/blob/v0.3.2/docs/USER_GUIDE.md) · [更新记录](https://github.com/echo-edai/LabVPN-client/blob/v0.3.2/CHANGELOG.md)

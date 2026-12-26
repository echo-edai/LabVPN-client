# LabVPN v0.3.1

**同济大学用户从 v0.3.0 升级后，请在「校内 VPN」重新填写统一身份认证账号和密码。** 默认接入方式已切换为学校公布的 MotionPro 网关 `vpn.tongji.cn:443`。先点「测试登录」，再到「总览」连接。已单独开通 aTrust 的账号仍可在「接入协议」中切换。

## 新功能

- **托盘快捷操作**。查看代理核心和校内 VPN 状态，连接、取消、断开、切换节点或打开设置。菜单支持中英文。[#1](https://github.com/echo-edai/LabVPN-client/issues/1)
- **实时分流诊断**。在「融合与规则」输入域名、IP 或网址，连接后可对照预计出口与实际链路。「实时命中」列出活动连接的规则、走向和流量。[#2](https://github.com/echo-edai/LabVPN-client/issues/2)
- **分享链接订阅**。支持逐行或 Base64 编码的 SS、SSR、VMess、VLESS、Trojan 和 Hysteria 2 链接列表。通过 HTTP、HTTPS 或本地文件导入，点「刷新」更新本地缓存。[#3](https://github.com/echo-edai/LabVPN-client/issues/3)

## 连接与分流修复

- 全局代理保留防环和局域网直连，其余请求走代理组。更换或刷新订阅后，若原先固定的节点已被移除，应用改用自动选点。
- 等待核心可以转发后再显示已连接，修复刚连接时校内请求偶尔返回 502 和总览流量曲线约 10 秒后停止更新的问题。
- 改进校内 VPN 意外断线后的恢复与提示。密码被拒绝或账号在其他设备登录时，应用会等待手动重连。更新内置 fdu-connect 至 `labvpn-a3`。

## 升级提示

- 安装前请从托盘退出旧版本。macOS 与 Linux 使用 TUN 的用户，断开连接后可在「设置 → 特权服务」更新服务。Windows 在需要时申请管理员授权。
- macOS 请按处理器选择 Apple Silicon 或 Intel 安装包。本次使用本地签名（ad-hoc），尚未进行 Apple 公证。

[用户指南](https://github.com/echo-edai/LabVPN-client/blob/v0.3.1/docs/USER_GUIDE.md) · [完整更新记录](https://github.com/echo-edai/LabVPN-client/blob/v0.3.1/CHANGELOG.md)

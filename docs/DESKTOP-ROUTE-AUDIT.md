# Claude 桌面登录与 LabVPN 路由核验

## 2026-11-22 本机复现（macOS arm64）

- 在 Claude 桌面端重载并重开，仍显示 `App unavailable in region`，未进入可登录界面。没有提交任何账号或凭据。
- LabVPN 实际从工作区的 v0.1.25 构建包运行，未使用 `/Applications` 中同版本号的另一份构建。系统路由表显示已有 LabVPN TUN，另有一个 Cage 的 mihomo 进程；后者是否处理这次请求未得到证实。
- 重试窗口内，能归属到 Claude 桌面进程的 LabVPN 记录显示已通过用户当前选定的订阅节点转发，未观察到这些记录走 `DIRECT` 或 `school`。这不证明所有连接都被 LabVPN 捕获，也不说明服务端收到的公网 IP 或采用的地区判定信号。
- [Anthropic 支持地区政策](https://www.anthropic.com/legal/supported-regions) 列出新加坡，未列出中国大陆，并明确按实际所在地判断。不以变更地区或服务端判断作为 LabVPN 路由回归测试。

## 修正与验证

- 连接日志和流量统计按实际出站识别 `DIRECT`。AI 平台连接记录不再附加其他请求的 IP 回显；旧记录保持原有保留策略，不进入新版看板。
- 从仓库根目录运行 `cargo test --offline --locked --workspace`。设置 `LABVPN_MIHOMO_BIN` 后另跑 `cargo test --offline --locked -p labvpn-desktop --test campus_forwarding -- --ignored`，验证两种混合端口协议的连接及控制接口返回的实际出站顺序。
- 前端使用 `npm run typecheck`、`npm run build:web` 验证。[深色](screenshots/outbound-history-dark.png)和[浅色](screenshots/outbound-history-light.png)走查使用模拟数据，不含真实节点或 IP。

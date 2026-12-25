# LabVPN v0.3.0

## 核心变更

- **支持同济大学 VPN**：在「并行配置 → 校内 VPN」选择「同济大学」，服务器会自动填为 `vpn2.tongji.edu.cn:443`。点击「登录并测试 aTrust」，在弹出的窗口完成学校的统一身份认证即可，不用在 LabVPN 里填写账号密码。`*.tongji.edu.cn`、`10.0.0.0/8` 和学校为你的账号开放的资源走校内 VPN，其余流量照常分流。
- **修复 Windows 登录后报 `invalid redirect url: data not found`**：登录窗口会抢先用掉一次性授权码，导致后续连接被网关拒绝。
- **修复 Windows 安装特权服务报 `No response from the updated helper`**：Windows 版不再安装系统服务，改为需要时启动。每次打开 LabVPN 后首次连接时弹出一次管理员授权，选「是」以 TUN 接管全部流量，选「否」则使用系统代理。
- **修复出口网卡选错**：装有 VMware 等虚拟网卡的电脑可能绑定到没有外网的网卡，现在跟随系统默认路由。

完整列表见 [CHANGELOG](https://github.com/echo-edai/LabVPN-client/blob/main/CHANGELOG.md)。

---

## 升级提示

- **Windows**：先从托盘退出 LabVPN，再运行安装包。不需要 TUN 时，在「设置」中关闭「启用 TUN 模式」，之后连接不再请求授权。
- **macOS / Linux**：先断开连接，再到「设置 → 特权服务」点击「更新 / 重装特权服务（先断开）」，把特权服务升级到 `0.3.0`。
- **复旦用户**：原有配置、登录方式与分流规则不变。
- **其他使用 aTrust 的学校**：可选择「其他网关」并填写服务器地址，尚未逐一验证，欢迎在 Issue 反馈。
- **macOS 安装说明**：`LabVPN.app` 应仅保留在 `/Applications/LabVPN.app`；如首次打开遇到系统未公证拦截，可在终端执行 `xattr -cr /Applications/LabVPN.app`。

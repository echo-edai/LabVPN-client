# LabVPN v0.5.0 · 点一下就能用

这一版重排了整个界面，加入订阅节点测速，并修复了「断开后再连接就报错」。

## 断开后再连接不再报错

有同学断开后再次连接，看到「校内 SOCKS5 127.0.0.1:11080 不可用 … SOCKS5 握手超时」。原因是上一次的校内连接程序卡住了，却没有被关掉，新的连接一直在等它回应。

现在：

- 点「断开」或退出 LabVPN 时，会关闭它启动的所有后台程序，并确认它们已经退出。
- 每次连接都从头启动。上次意外退出留下的程序，下次打开时自动清理。
- 校内连接程序在使用中卡死，会自动换新的，不用手动处理。
- 需要的端口被别的软件占用时，校内连接会自动换一个，其他情况点「一键修复」。别的软件不受影响。

## 新界面

![首页](https://raw.githubusercontent.com/echo-edai/LabVPN-client/v0.5.0/docs/screenshots/v0.5.0/home-light.png)

- **第一次打开有三步向导**：选学校 → 粘贴订阅链接 → 开始连接。没有订阅可以跳过，只用订阅也可以。
- **首页只有一个大按钮**。下面直接写明现在能访问什么：国外网站走哪个节点、延迟多少，校园网能不能打开。
- **出错时告诉你怎么办**。每种情况都有一句原因和一个处理按钮，例如「检查登录」「一键修复」「换成最快的节点」。原始报错收在「技术详情」里，可以复制给别人求助。
- 分流规则、流量统计、SSH 转发和运行日志都还在，收进了左侧的「高级」。

## 看清自己的订阅

![节点](https://raw.githubusercontent.com/echo-edai/LabVPN-client/v0.5.0/docs/screenshots/v0.5.0/nodes-light.png)

「节点」页列出订阅里的全部节点，连接前后都可以点「测速全部节点」。能用的按快慢排列，连不上的单独标出，还能按地区和名称查找。剩余流量、到期时间和服务商公告也在这一页。

测的是延迟，也就是响应快慢，不是下载速度，所以几乎不花流量。

## 升级前请看

- **Windows**：所有软件都走 LabVPN 时，需要管理员授权。现在断开会一并关闭这个高权限程序，所以每次断开后再连接都会弹出一次授权窗口，点「是」即可。点「重新连接」不会再问。
- **macOS / Linux**：安装过后台服务的，升级后可以直接连接。方便时先断开，到「设置 → 哪些软件走 LabVPN」点「更新后台服务」。断开时代理核心会关闭，系统服务本身保留待命，不处理流量。
- 原有的账号、订阅、规则和配色都会保留。
- 安装包没有 Apple 公证和 Windows 签名。macOS 首次打开请右键 →「打开」，Windows 提示时选「仍要运行」。

界面截图使用模拟数据。[深色首页](https://github.com/echo-edai/LabVPN-client/blob/v0.5.0/docs/screenshots/v0.5.0/home-dark.png) · [第一次打开](https://github.com/echo-edai/LabVPN-client/blob/v0.5.0/docs/screenshots/v0.5.0/wizard.png) · [出错提示](https://github.com/echo-edai/LabVPN-client/blob/v0.5.0/docs/screenshots/v0.5.0/problem.png) · [用户指南](https://github.com/echo-edai/LabVPN-client/blob/v0.5.0/docs/USER_GUIDE.md)

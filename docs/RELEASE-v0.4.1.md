# LabVPN v0.4.1 · 西瓜大王与双校分流

本次更新带来「西瓜大王」主题，也支持同时连接复旦和同济。升级保留已有配色和单校设置。

## 西瓜大王

小狗把西瓜举到嘴边，刚偷吃一口，舌尖还留在嘴角。这个表情用在桌面图标和侧边栏。总览里的小狗有一对会接收信号的耳朵，点它就能连接或断开。

![两只耳朵垂下、竖起一只、两耳竖起。瓜瓤一直是珊瑚红。](https://raw.githubusercontent.com/echo-edai/LabVPN-client/v0.4.1/apps/desktop/src/assets/watermelon/states.webp)

首次使用默认启用「西瓜大王」。老用户可以在 **设置 → 外观 → 配色风格** 切换。浅色像奶油纸，深色用可可棕打底。下载和上传分别用瓜瓤红实线和瓜皮绿虚线。

## 西瓜大王的工作日

| 画面 | 在哪里能看到 |
| --- | --- |
| 瓜皮帽滑下来挡住眼睛 | 核心或已启用的校内 VPN 报错时，总览保留错误详情 |
| 拿放大镜检查一颗瓜子 | 总览的校园网检测卡片 |
| 抱着西瓜往前冲 | 点击「重连」后，直到重连结束 |
| 吃剩一小片瓜皮，仰面睡着 | 核心停止时的实时流量卡片 |

![设置中的四幅工作日插画](https://raw.githubusercontent.com/echo-edai/LabVPN-client/v0.4.1/docs/screenshots/v0.4.1/workday.png)

## 同时连接复旦与同济

在「校内 VPN」开启「复旦与同济同时连接」，分别配置两校账号和端口。双校开关默认关闭。启用后，同济域名和 `100.64.128.0/17` 走同济，重叠的 `10.x` 地址默认走复旦，更具体的规则优先。总览和托盘会分别显示两校状态。详见[双校使用指南](https://github.com/echo-edai/LabVPN-client/blob/v0.4.1/docs/USER_GUIDE.md#同时连接复旦和同济)。

## 升级与兼容

- 双耳竖起代表流量核心已启动。请分别查看各校 VPN 和订阅出口的状态。切换配色无需重连。
- 升级前请保存工作并从托盘退出旧版。使用 TUN 的 macOS 和 Linux 用户请在断开后前往「设置 → 特权服务」更新服务。macOS 的 ad-hoc 签名未经 Apple 公证。
- 需要退回旧版时，请先切回「暖陶砂」等旧版支持的配色，等待自动保存。旧版无法识别新增的 `watermelon` 配置值。

界面截图使用模拟数据。[浅色总览](https://github.com/echo-edai/LabVPN-client/blob/v0.4.1/docs/screenshots/v0.4.1/overview-light.png) · [深色总览](https://github.com/echo-edai/LabVPN-client/blob/v0.4.1/docs/screenshots/v0.4.1/overview-dark.png) · [空闲状态](https://github.com/echo-edai/LabVPN-client/blob/v0.4.1/docs/screenshots/v0.4.1/idle.png) · [English](https://github.com/echo-edai/LabVPN-client/blob/v0.4.1/docs/screenshots/v0.4.1/overview-en.png)

import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { load } from "./load.mjs";

const { zhCN, enUS } = load("locales/zh-CN", "locales/en-US");
const read = (file) => readFileSync("src/" + file, "utf8");

test("双语文案键和变量一致", () => {
  assert.deepEqual(Object.keys(zhCN).sort(), Object.keys(enUS).sort());
  const names = (s) => [...new Set(s.match(/\{\w+\}/g) || [])].sort();
  for (const key of Object.keys(zhCN)) assert.deepEqual(names(zhCN[key]), names(enUS[key]), key);
});

test("默认页面、首次授权、验证框、反馈及动态文案不用技术词", () => {
  // 收起的设置、技术详情正文和高级工具本身不在默认页中。
  const paths = ["App.tsx", "lib/access.ts", "stores/app.ts", "components/layout/Sidebar.tsx",
    "components/layout/AppShell.tsx", "components/layout/PageBoundary.tsx", "components/layout/PageHeader.tsx", "components/ui/Feedback.tsx",
    "components/ui/Form.tsx", ...["Dashboard", "Wizard", "Settings", "SetupCampusVpn", "SetupSubscription"]
      .map((name) => "pages/" + name + ".tsx"),
    ...["AccessList", "ConnectHero", "NodeList", "SubscriptionOverview", "SubscriptionInput", "SchoolPicker",
      "Preferences", "ServicePrompt", "VpnAuthDialog", "UpdateDialog", "TechnicalDetails"]
      .map((name) => "components/features/" + name + ".tsx")];
  const keys = new Set(Object.keys(zhCN).filter((k) =>
    /^(home|node|nav|format|setup|issue|reason|prefs|service|campus|sub|themePreset)\./.test(k)));
  for (const path of paths) {
    for (const [, key] of read(path).matchAll(/"([A-Za-z][\w.]*\.[\w.]+)"/g)) {
      if (key in zhCN) keys.add(key);
    }
  }
  assert.ok(keys.size > 180);
  const forbidden = /核心|内核|端口|融合|规则集|网关|协议|mihomo|fdu-connect|SOCKS5|helper|provider|YAML|\b(?:tun|kernel|core|ports?|gateway|protocol|aTrust|MotionPro|EasyConnect|vmess|vless|trojan|ssr?|shadowsocks|hysteria[ -]?2?|hy2|tuic|wireguard)\b/i;
  const bad = [...keys].flatMap((k) => [zhCN[k], enUS[k]].filter((v) => forbidden.test(v)).map((v) => [k, v]));
  assert.deepEqual(bad, []);
});

test("组件文件不超过 200 行，不直接调用 Tauri", () => {
  for (const path of readdirSync("src", { recursive: true }).filter((p) => p.endsWith(".tsx"))) {
    const source = read(path);
    assert.ok(source.trimEnd().split("\n").length <= 200, path);
    assert.doesNotMatch(source, /@tauri-apps|\binvoke\s*\(|extends (?:React\.)?Component/, path);
    assert.doesNotMatch(source, /text-\[(?:[0-9]|1[01])(?:\.\d+)?px\]/, path);
  }
});

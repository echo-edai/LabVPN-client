import test from "node:test";
import assert from "node:assert/strict";
import { load } from "./load.mjs";

const { speed, regionOf, results, listNodes, displayName, validSubscriptionLink, translateFailure, campusFailure, mainFailure, connectionHints,
  translate, redact, trafficUsage, formatDuration, relativeTime, formatBytes, formatClock } =
  load("lib/problems", "lib/nodes", "lib/format", "locales");

const node = (name, delay, status = "ok") => ({ name, delay, status, protocol: "ss", testedAt: null });
const nodes = [node("UK", null, "timeout"), node("日本 01", 180), node("香港", 52), node("JP-02", 52),
  node("新加坡", null, "unknown"), node("JP-03", null, "error")];

test("快慢边界、缺失值和无效值", () => {
  assert.deepEqual([0, 149, 150, 299, 300, null, -1, NaN].map((n) => speed(node("x", n))),
    ["fast", "fast", "normal", "normal", "slow", "unknown", "unknown", "unknown"]);
  for (const state of ["error", "timeout", "testing", "unknown"]) {
    assert.equal(speed(node("x", 50, state)), ["error", "timeout"].includes(state) ? "down" : state);
  }
});

test("按国旗、中文、英文、城市和缩写识别地区，不把普通单词当地区", () => {
  for (const [name, expected] of Object.entries({ "🇭🇰 01": "hk", "Hong Kong": "hk", "臺灣": "tw", "台北": "tw",
    "JP-02": "jp", "Singapore": "sg", "USA 01": "us", "首尔": "kr", "伦敦": "gb", "Frankfurt": "de",
    "Russia": "other", "Design": "other", "未知": "other" })) assert.equal(regionOf(name), expected, name);
});

test("当前节点置顶，延迟相同保持顺序，未测排在不可用之前，不改原数据", () => {
  const names = (query) => listNodes(nodes, query).map((n) => n.name);
  assert.deepEqual(names({}), ["香港", "JP-02", "日本 01", "新加坡", "UK", "JP-03"]);
  assert.deepEqual(names({ original: true }), ["UK", "日本 01", "香港", "JP-02", "新加坡", "JP-03"]);
  assert.deepEqual(names({ current: "日本 01", original: true }).slice(0, 3), ["日本 01", "UK", "香港"]);
  assert.deepEqual(names({ current: "UK", filter: "ok", region: "jp" }), ["JP-02", "日本 01"]);
  assert.deepEqual(names({ region: "jp", search: " jp-0 ", filter: "down" }), ["JP-03"]);
  assert.equal(names({ current: "JP-03" })[0], "JP-03");
  assert.deepEqual(results(nodes), { count: 3, down: 2, fastest: nodes[2] });
  assert.equal(results([]).fastest, undefined);
});

test("八种校园错误及清理错误都对应可执行的下一步和双语说明", () => {
  const actions = { reuseUnavailable: "managed", portBusy: "ports", signIn: "account", cancelled: "connect",
    timeout: "restart", network: "restart", exited: "restart", unknown: "restart" };
  for (const [errorKind, action] of Object.entries(actions)) {
    const problem = translateFailure(campusFailure({ enabled: true, state: "error", errorKind, lastError: "test" }, true));
    assert.equal(problem.kind, errorKind);
    assert.equal(problem.action, action);
    assert.equal(problem.second, true);
    for (const key of [problem.title, problem.body]) {
      assert.notEqual(translate("zh-CN", key), key);
      assert.notEqual(translate("zh-CN", key), translate("en-US", key));
    }
  }
  assert.equal(campusFailure({ enabled: true, state: "running", errorKind: "timeout" }), null);
  assert.equal(translateFailure({ code: "cleanup", raw: "port busy" }).action, "disconnect");
  assert.equal(translateFailure({ raw: "command repair_ports not found" }).action, "settings");
});

test("旧后端分清占用、握手超时和会话失效，明确分类优先", () => {
  for (const raw of ["address already in use", "EADDRINUSE", "端口被占用", "port 7897 busy"]) {
    assert.equal(translateFailure({ raw }).kind, "portBusy");
  }
  assert.equal(translateFailure({ code: "port_error", raw: "握手超时" }).kind, "timeout");
  assert.equal(translateFailure({ code: "port_error", raw: "SOCKS5 handshake timed out", managed: false }).kind, "reuseUnavailable");
  assert.equal(translateFailure({ raw: "session expired" }).body, "reason.expired");
  assert.equal(translateFailure({ raw: "SOCKS5 port busy", errorKind: "network" }).kind, "network");
  assert.equal(translateFailure({ raw: "cancelled" }).kind, "cancelled");
  assert.equal(translateFailure({ raw: "unknown error" }).kind, "connection");
});

test("订阅名称可区分，网址只留域名，技术详情不带订阅令牌或密码", () => {
  assert.equal(displayName("  香港 ss 01  ", "fallback"), "香港 ss 01");
  assert.equal(displayName("香港 vmess 01", "fallback"), "香港 vmess 01");
  assert.equal(displayName("官网 https://user:secret@example.org:80/sub?k=private", "fallback"), "官网 example.org");
  assert.equal(displayName("  ", "fallback"), "fallback");
  assert.doesNotMatch(redact("https://example.invalid/a?key=private password=private token:private"), /private/);
});

test("流量合计上行与下行，按剩余比例显示，不把未知配额当零", () => {
  const info = trafficUsage({ upload: 256, download: 768, total: 4096 });
  assert.deepEqual([info.used, info.left, info.ratio], [1024, 3072, 0.75]);
  assert.equal(trafficUsage({ upload: 900, download: 109, total: 1000 }).ratio, 0);
  assert.equal(trafficUsage(null).ratio, null);
  assert.match(trafficUsage({ total: 0, upload: 10, download: 20 }).remaining, /已用 30 B/);
  assert.equal(formatBytes(Infinity), "0 B");
});

test("到期时间为秒，覆盖已过期、不到一天、超过一天、无数据和英文", () => {
  const now = 1767225600000;
  const usage = (sec, lang) => trafficUsage({ expire: now / 1000 + sec }, lang, now);
  assert.equal(usage(0).expired, true);
  assert.equal(usage(-100).expireText, "订阅已到期");
  assert.match(usage(120).expireText, /不到 1 天/);
  assert.match(usage(86400).expireText, /还有 1 天/);
  assert.match(usage(86401, "en-US").expireText, /2 days/i);
  assert.equal(trafficUsage(null).expireText, "没有到期信息");
  assert.equal(formatDuration(7380), "2 小时 3 分");
  assert.equal(relativeTime("not-a-time"), "还没更新");
  assert.equal(formatClock("2026-12-30T08:21:09.000Z"), "08:21:09");
});

test("握手超时不等于占用，明确的学校错误优先，断开后不沿用旧故障", () => {
  const vpn = { enabled: true, state: "error", errorKind: "reuseUnavailable", lastError: "service unavailable" };
  const old = { code: "port_error", raw: "SOCKS5 127.0.0.1:11080 handshake timeout" };
  assert.equal(translateFailure(old).kind, "timeout");
  assert.equal(translateFailure(mainFailure(old, null, vpn, null)).action, "managed");
  assert.equal(translateFailure(mainFailure({ ...old, code: "cleanup" }, null, vpn, null)).kind, "cleanup");
  assert.equal(mainFailure(null, { running: false, state: "idle" }, vpn, null), null);
  assert.equal(mainFailure(null, { running: true }, { ...vpn, enabled: false }, null), null);
  assert.equal(mainFailure(null, { running: true }, null, vpn).second, true);
});

test("导入订阅接受完整网址和本地文件，拒绝残缺或带多余文字的链接", () => {
  for (const link of ["https://example.invalid/test?k=123", "http://localhost:8000", "file:///Users/a b/test.txt"]) {
    assert.equal(validSubscriptionLink(link), true, link);
  }
  for (const link of ["", "file:///", "http:/bad", "https://", "https://a:abc/", "https://a/ extra", "ftp://a", "test"]) {
    assert.equal(validSubscriptionLink(link), false, link);
  }
});

test("后端错误码逐项匹配修复路径，不依赖系统返回的语言", () => {
  const codes = {
    port: "ports", vpnForward: "advanced", helper_declined: "service", helper: "service",
    helper_version: "service", tun_not_ready: "service", engine: "connect", mihomo: "connect",
    core: "connect", io: "connect", startup: "connect", systemProxy: "connect", secrets: "connect",
    config: "settings", subscription: "nodes", yaml: "nodes", lifecycle: "connect", cleanup: "disconnect",
    vpn: "restart", vpnAuth: "restart", reuseUnavailable: "managed", unexpected: "connect",
  };
  for (const [code, action] of Object.entries(codes)) {
    const problem = translateFailure({ code, raw: "0x1234" });
    assert.equal(problem.action, action, code);
    for (const key of [problem.title, problem.body]) {
      assert.notEqual(translate("zh-CN", key), key, code);
      assert.notEqual(translate("zh-CN", key), translate("en-US", key), code);
    }
  }
  for (const code of ["vpn", "vpnAuth", "reuseUnavailable"]) {
    const school = { enabled: true, state: "error", errorKind: "signIn", lastError: "expired" };
    const selected = mainFailure({ code, raw: "" }, null, null, school);
    assert.equal(translateFailure(selected).action, "account");
    assert.equal(selected.second, true);
  }
  assert.equal(translateFailure({ code: "config", raw: "campusVpn.server" }).action, "campus");
  assert.equal(translateFailure({ code: "lifecycle", raw: "连接已取消" }).kind, "cancelled");
  assert.equal(translateFailure({ code: "lifecycle", raw: "Connection cancelled" }).kind, "cancelled");
});

test("首页只显示当前语言、影响使用的连接提示", () => {
  const warnings = ["仅供排查的诊断", "甲 / A", "乙 / B", "甲 / A", "丙 / C", "丁 / D"];
  assert.deepEqual(connectionHints({ running: true, warnings }, "zh-CN"), ["甲", "乙", "丙"]);
  assert.deepEqual(connectionHints({ running: true, warnings }, "en-US"), ["A", "B", "C"]);
  assert.deepEqual(connectionHints({ running: false, warnings }, "zh-CN"), []);
  assert.deepEqual(connectionHints(null, "zh-CN"), []);
});

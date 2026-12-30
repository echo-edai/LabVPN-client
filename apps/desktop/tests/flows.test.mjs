import test from "node:test";
import assert from "node:assert/strict";
import { preview } from "./preview.mjs";

test("全新安装，跳过学校或选择双校，密码只通过 secrets 传递", async (t) => {
  const { app, schoolDraft, changeSchool, campusUpdates, tongjiKey, isSetupComplete, hasAccess } = await preview(t, "fresh");
  const c = app().config;
  assert.equal(isSetupComplete(c), false);
  const draft = schoolDraft(c);
  const choose = (which) => changeSchool(draft, which, app().envelope.fudanDefaults, c);
  assert.equal(hasAccess(campusUpdates(choose("none")).apply(c)), false);
  const both = choose("both");
  both.password2 = "example-only";
  both.second.username = "student";
  const { apply, secrets } = campusUpdates(both);
  assert.equal(secrets[tongjiKey], "example-only");
  assert.ok(!JSON.stringify(apply(c)).includes("example-only"));
  assert.notEqual(both.primary.socksPort, both.second.socksPort);
  assert.equal(await app().patchConfig(apply, { secrets }), true);
  assert.equal(await app().importSubscription("https://example.invalid/test"), true);
  assert.equal(app().subscription.proxyCount, 68);
  app().requestConnection();
  assert.equal(app().permission, true);
  await app().authorize("browser");
  assert.equal(app().engine.mode, "systemProxy");
  await app().disconnect();
});

test("Windows 只在第一次解释系统授权，断开后再连接直接请求", async (t) => {
  const saved = new Map();
  const original = Object.getOwnPropertyDescriptor(globalThis, "localStorage");
  Object.defineProperty(globalThis, "localStorage", { configurable: true, value: {
    getItem: (key) => saved.get(key) ?? null, setItem: (key, value) => saved.set(key, value),
  } });
  t.after(() => original ? Object.defineProperty(globalThis, "localStorage", original) : delete globalThis.localStorage);
  const { app } = await preview(t, "fresh&os=windows");
  await app().patchConfig((c) => ({ ...c, campusVpn: { ...c.campusVpn, enabled: true } }));
  const idle = async () => { while (app().busy) await new Promise((resolve) => setTimeout(resolve, 10)); };
  app().requestConnection();
  assert.equal(app().permission, true);
  await app().authorize("cancel");
  app().requestConnection();
  assert.equal(app().permission, true, "没有同意过，下次仍要解释");
  await app().authorize("windows");
  assert.equal(app().engine.running, true);
  await app().disconnect();
  await app().refreshSystemInfo();
  assert.equal(app().system.helperRunning, false);
  app().requestConnection();
  assert.equal(app().permission, false);
  await idle();
  assert.equal(app().engine.running, true);
});

test("后台服务装了却没在运行，点连接会请用户重新安装", async (t) => {
  const { app } = await preview(t, "idle&service=off");
  assert.equal(app().system.helperInstalled, true);
  assert.equal(app().system.helperRunning, false);
  await app().requestConnection();
  assert.equal(app().permission, true);
  assert.equal(app().busy, null);
  await app().authorize("install");
  assert.equal(app().system.helperRunning, true);
  assert.equal(app().engine.mode, "tun");
});

test("后台服务只是启动得晚，点连接不打扰用户", async (t) => {
  const { app, useAppStore } = await preview(t, "idle");
  useAppStore.setState({ system: { ...app().system, helperRunning: false } });
  await app().requestConnection();
  assert.equal(app().permission, false);
  assert.equal(app().engine.running, true);
});

test("确认后台服务时点取消，不再继续连接", async (t) => {
  const { app } = await preview(t, "idle&service=off");
  const pending = app().requestConnection();
  assert.equal(app().busy, "connect");
  await app().disconnect();
  await pending;
  assert.equal(app().permission, false);
  assert.equal(app().engine.running, false);
  assert.equal(app().busy, null);
});

test("连接中立即取消，迟到的成功或报错都不能覆盖断开状态", async (t) => {
  const { app } = await preview(t, "idle");
  const pending = app().connect();
  assert.equal(app().busy, "connect");
  await new Promise((resolve) => setTimeout(resolve, 300));
  assert.equal(app().engine.state, "starting");
  await app().disconnect();
  assert.equal(app().engine.state, "idle");
  assert.equal(await pending, false);
  assert.equal(app().failure, null);
  assert.equal(app().busy, null);
  assert.equal(app().engine.running, false);
  assert.equal(app().toasts.length, 0);
});

test("连续十次 mock 连接和断开，状态都回到空闲", async (t) => {
  const { app } = await preview(t, "idle");
  for (let i = 0; i < 10; i++) {
    assert.ok(await app().connect());
    assert.equal(app().engine.running, true);
    await app().disconnect();
    assert.equal(app().engine.running, false);
    assert.equal(app().busy, null);
  }
});

test("未连接时逐个返回测速，过滤其他订阅的事件，停止后保留部分结果", async (t) => {
  const { app, nodes, useNodes } = await preview(t, "idle");
  await nodes().sync(app().config, false);
  const { nodes: list, notices } = nodes().data;
  assert.equal(list.length, 68);
  assert.ok(notices.length >= 2);
  const done = [];
  const stop = useNodes.subscribe((state) => {
    if (state.progress) done.push(state.progress.done);
  });
  const task = nodes().test();
  nodes().receive({ subscriptionId: "wrong", node: { ...list[0], delay: 1, status: "ok" }, done: 9, total: 10 });
  assert.equal(nodes().progress.done, 0);
  await new Promise((resolve) => setTimeout(resolve, 1100));
  await nodes().cancel();
  stop();
  await task;
  const seen = nodes().data.nodes.filter((n) => n.testedAt).length;
  assert.ok(seen > 0 && seen < list.length);
  assert.deepEqual(done.slice(0, 3), [0, 1, 2]);
  assert.equal(nodes().data.testing, false);
  assert.ok(!nodes().data.nodes.some((n) => n.status === "testing"));
});

test("连接时验证当前节点，测速、手选、恢复自动都无需重启，断开中止测速", async (t) => {
  const { app, nodes, results, api } = await preview(t, "node-down");
  const startedAt = app().engine.startedAt;
  const pending = nodes().sync(app().config, true);
  assert.equal(nodes().checked, null);
  await pending;
  assert.equal(nodes().checked, nodes().data.current);
  assert.equal(nodes().data.nodes[0].status, "timeout");
  const best = await nodes().fastest();
  assert.ok(best && results(nodes().data.nodes).down > 1);
  assert.ok(await app().chooseNode(best));
  assert.equal(nodes().data.current, best);
  assert.equal(app().config.nodeSelection.mode, "manual");
  await new Promise((resolve) => setTimeout(resolve, 1200));
  assert.ok(await app().chooseNode(null));
  assert.equal(nodes().data.mode, "auto");
  assert.equal(nodes().data.current, best);
  assert.equal(app().engine.startedAt, startedAt);
  await app().disconnect();
  assert.equal((await api.getSubscriptionNodes()).testing, false);
});

test("旧版后端保留候选列表，初始化出错可重试", async (t) => {
  const { app, nodes } = await preview(t, "legacy");
  await nodes().sync(app().config, true);
  assert.ok(nodes().legacy && nodes().data.nodes.length);
  assert.equal(nodes().checked, null);
  assert.ok(await app().chooseNode(nodes().data.nodes[1].name));
});

test("快照不可用时结束加载，保留重试所需状态", async (t) => {
  const { app } = await preview(t, "init-error");
  assert.ok(app().initError);
  assert.equal(app().loading, false);
  await app().init();
  assert.ok(app().initError);
  assert.equal(app().toasts.length, 0);
});

for (const scene of ["reuse", "campus-error", "port-error"]) {
  test(scene + " 只出现一次失败，修复后连接正常", async (t) => {
    const { app, campusFailure } = await preview(t, scene);
    const current = app();
    const failure = campusFailure(current.vpn) ?? { raw: current.engine.lastError };
    assert.ok(failure.raw);
    await current.repair(failure);
    assert.ok(app().engine.running);
    assert.equal(app().vpn.state, "running");
    assert.equal(app().config.campusVpn.managed, true);
    if (scene === "port-error") assert.equal(app().config.engine.mixedPort, 7898);
    assert.equal(app().failure, null);
    assert.equal(app().toasts.length, 0);
  });
}

test("测速途中切换订阅，中止旧测速并忽略迟到的进度", async (t) => {
  const { app, nodes } = await preview(t, "idle");
  await nodes().sync(app().config, false);
  const original = nodes().data;
  const task = nodes().test();
  await new Promise((resolve) => setTimeout(resolve, 400));
  const target = app().config.subscription.profiles[1];
  assert.equal(await app().selectSubscription(target.id), true);
  await nodes().sync(app().config, false);
  await task;
  nodes().receive({ subscriptionId: original.subscriptionId, node: { ...original.nodes[0], delay: 7, status: "ok" },
    done: 67, total: 68 });
  assert.equal(nodes().data.subscriptionId, target.id);
  assert.equal(nodes().data.nodes.length, 32);
  assert.equal(nodes().data.testing, false);
  assert.equal(nodes().progress, null);
  assert.equal(nodes().data.nodes[0].delay, null);
});

test("同济单校切到双校保留账号，检测不兼容的自定义设置和重复位置", async (t) => {
  const { app, changeSchool, schoolDraft, schoolNumberError, requiresSingleSchool } = await preview(t, "idle");
  const c = app().config;
  const change = (d, s) => changeSchool(d, s, app().envelope.fudanDefaults, c);
  const solo = change(schoolDraft(c), "tongji");
  solo.primary.username = "example";
  assert.equal(requiresSingleSchool(solo.primary), false);
  assert.equal(requiresSingleSchool({ ...solo.primary, port: 9090 }), true);
  const both = change(solo, "both");
  assert.equal(both.second.username, "example");
  assert.equal(both.primary.username, "");
  assert.equal(schoolNumberError(both, c), null);
  both.second.socksPort = both.primary.socksPort;
  assert.equal(schoolNumberError(both, c), "campus.checkSettings");
});

test("订阅导入失败保留一个可重试的错误，重试能恢复", async (t) => {
  const { app } = await preview(t, "fresh&fault=subscription");
  const errors = [];
  const attempt = () => app().importSubscription("https://example.invalid/test", undefined, (raw) => errors.push(raw));
  assert.equal(await attempt(), false);
  assert.equal(errors.length, 1);
  assert.equal(app().toasts.length, 0);
  assert.equal(app().busy, null);
  assert.equal(await attempt(), true);
  assert.equal(app().subscription.proxyCount, 68);
  assert.equal(errors.length, 1);
});

test("升级后提示更新后台服务，旧服务仍能连接", async (t) => {
  const { app, serviceOutdated } = await preview(t, "idle&service=v0.4.1");
  await app().refreshSystemInfo();
  assert.equal(serviceOutdated(app().system), true);
  assert.equal(await app().connect() !== false && app().engine.running, true);
  await app().disconnect();
  await app().installHelper();
  assert.equal(serviceOutdated(app().system), false);
  assert.equal(serviceOutdated({ ...app().system, helperVersion: null }), false);
  assert.equal(serviceOutdated(null), false);
});

import test from "node:test";
import assert from "node:assert/strict";
import { preview } from "./preview.mjs";

test("连接后读回实际配置，再保存界面选项不会写回旧端口或提示待生效", async (t) => {
  const { app, api } = await preview(t, "idle&fault=move");
  const initial = app().config.campusVpn.socksPort;
  assert.notEqual(initial, 12345);
  await app().connect();
  assert.equal(app().config.campusVpn.socksPort, 12345);
  assert.equal(app().config.engine.controllerPort, 12346);
  assert.equal(app().needsApply, false);
  assert.ok(await app().patchConfig((c) => ({ ...c, ui: { ...c.ui, tray: !c.ui.tray } })));
  const saved = (await api.getConfig()).config;
  assert.equal(saved.campusVpn.socksPort, 12345);
  assert.equal(saved.engine.controllerPort, 12346);
  assert.equal(app().needsApply, false);
});

test("合并同一批配置通知，后来的设置写入排在读取之后", async (t) => {
  const { app, api, EVENTS, emitMock } = await preview(t, "idle");
  const read = api.getConfig;
  const updated = structuredClone(app().envelope);
  updated.config.campusVpn.socksPort = 11442;
  let calls = 0;
  t.mock.method(api, "getConfig", async () => {
    calls++;
    if (calls > 1) return read();
    await new Promise((resolve) => setTimeout(resolve, 200));
    return updated;
  });
  for (let i = 0; i < 5; i++) emitMock(EVENTS.configChanged, null);
  const save = app().patchConfig((c) => {
    assert.equal(calls, 1);
    assert.equal(c.campusVpn.socksPort, 11442);
    return { ...c, ui: { ...c.ui, tray: false } };
  });
  assert.ok(await save);
  assert.equal((await read()).config.campusVpn.socksPort, 11442);
});

test("校园网草稿只写入改动字段，保留后来变更的端口、学校账号和域名", async (t) => {
  const { app, schoolDraft, campusUpdates } = await preview(t, "dual");
  const base = app().config;
  const draft = schoolDraft(base);
  draft.primary = { ...draft.primary, skipWhenOnCampus: !base.campusVpn.skipWhenOnCampus };
  const latest = structuredClone(base);
  latest.campusVpn.socksPort = 11229;
  latest.tongjiVpn.username = "updated";
  latest.routing.extraCampusDomains = ["example.invalid"];
  const next = campusUpdates(draft, base).apply(latest);
  assert.equal(next.campusVpn.socksPort, 11229);
  assert.equal(next.tongjiVpn.username, "updated");
  assert.deepEqual(next.routing.extraCampusDomains, ["example.invalid"]);
  assert.equal(next.campusVpn.skipWhenOnCampus, draft.primary.skipWhenOnCampus);
});

test("连续点连接、断开和重新连接各自只发起一次请求", async (t) => {
  const { app, api } = await preview(t, "idle");
  for (const [action, method] of [["connect", "startEngine"], ["restart", "restartEngine"], ["disconnect", "stopEngine"]]) {
    const spy = t.mock.method(api, method);
    await Promise.all([app()[action](), app()[action](), app()[action]()]);
    assert.equal(spy.mock.callCount(), 1);
    assert.equal(app().busy, null);
  }
  assert.equal(app().engine.running, false);
});

test("收尾中只自动重试一次，主动取消不再重试或提示失败", async (t) => {
  const { app, api } = await preview(t, "idle");
  const start = t.mock.method(api, "startEngine", async () => { throw { code: "lifecycle", message: "wait" }; });
  await app().connect();
  assert.equal(start.mock.callCount(), 2);
  assert.equal(app().failure.code, "lifecycle");
  start.mock.mockImplementation(async () => { throw { code: "lifecycle", message: "已取消" }; });
  await app().connect();
  assert.equal(start.mock.callCount(), 3);
  assert.equal(app().failure, null);
});

test("系统授权失败仍可切到浏览器范围并连接", async (t) => {
  const { app, api } = await preview(t, "idle&os=windows");
  const start = api.startEngine;
  const failing = t.mock.method(api, "startEngine", async () => { throw { code: "helper_declined", message: "denied" }; });
  await app().connect();
  assert.equal(app().failure.code, "helper_declined");
  failing.mock.mockImplementation(start);
  await app().authorize("browser");
  assert.equal(app().engine.running, true);
  assert.equal(app().config.engine.tun.enabled, false);
  assert.equal(app().config.engine.systemProxy, true);
  assert.equal(app().failure, null);
});

test("切换订阅时原来的手选节点已下线，配置和节点页一起恢复自动", async (t) => {
  const { app, nodes } = await preview(t, "idle");
  await nodes().sync(app().config, false);
  assert.ok(await app().chooseNode(nodes().data.nodes[65].name));
  assert.equal(app().config.nodeSelection.mode, "manual");
  await app().selectSubscription(app().config.subscription.profiles[1].id);
  await nodes().sync(app().config, false);
  assert.equal(app().config.nodeSelection.mode, "auto");
  assert.equal(nodes().data.mode, "auto");
  assert.equal(app().config.nodeSelection.selected, null);
});

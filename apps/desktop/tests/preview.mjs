import { load } from "./load.mjs";

// 只缩短 mock 的等待，保留事件顺序和真实的 store / IPC 调用链。
export async function preview(t, scene) {
  const timer = globalThis.setTimeout;
  t.mock.method(globalThis, "setTimeout", (fn, ms, ...args) => timer(fn, Math.ceil(ms / 25), ...args));
  globalThis.location = new URL("http://localhost/?scene=" + scene);
  const api = load("stores/app", "stores/nodes", "lib/ipc", "lib/access", "lib/problems",
    "lib/mockNodes", "lib/setup", "lib/schools", "lib/nodes", "lib/constants");
  delete globalThis.location;
  const app = api.useAppStore.getState;
  const nodes = api.useNodes.getState;
  t.after(api.listenForNodes());
  await app().init();
  api.stopMockTraffic();
  return { ...api, app, nodes };
}

import { buildSync } from "esbuild";
import { createRequire } from "node:module";
import { resolve } from "node:path";

// 在内存打包，Node 22 无需 TypeScript 加载器，也不留下测试产物。
export function load(...files) {
  const result = buildSync({
    stdin: {
      contents: files.map((file) => `export * from "@/${file}";`).join("\n"),
      resolveDir: process.cwd(),
      loader: "ts",
    },
    alias: { "@": resolve("src") },
    platform: "node",
    format: "cjs",
    bundle: true,
    write: false,
  });
  const module = { exports: {} };
  const evaluate = new Function("module", "require", "exports", result.outputFiles[0].text);
  evaluate(module, createRequire(import.meta.url), module.exports);
  return module.exports;
}

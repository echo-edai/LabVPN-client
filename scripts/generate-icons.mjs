/** 用已有的 Tauri CLI 将同一份舔嘴款原稿打包成桌面图标。 */
import { execFileSync } from "node:child_process";
import { copyFileSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("../", import.meta.url));
const app = join(root, "apps/desktop");
const cli = createRequire(join(app, "package.json")).resolve("@tauri-apps/cli/tauri.js");
const work = join(root, "work/icons");
const output = join(app, "src-tauri/icons");
mkdirSync(work, { recursive: true });
mkdirSync(output, { recursive: true });

// 桌面图标使用同一圆角遮罩，避免各平台显示不一致。
const png = readFileSync(join(root, "resources/icons/icon-1024.png")).toString("base64");
const input = join(work, "labvpn.svg");
writeFileSync(
  input,
  `<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="1024" height="1024">
    <defs><clipPath id="tile"><rect width="1024" height="1024" rx="222"/></clipPath></defs>
    <image clip-path="url(#tile)" width="1024" height="1024" xlink:href="data:image/png;base64,${png}"/>
  </svg>`,
);
for (const sizes of [[], ["--png", "512", "--png", "1024"]]) {
  execFileSync(process.execPath, [cli, "icon", input, "-o", work, ...sizes], { stdio: "inherit" });
}
for (const name of ["32x32.png", "128x128.png", "128x128@2x.png", "512x512.png", "icon.icns", "icon.ico"]) {
  copyFileSync(join(work, name), join(output, name));
}
copyFileSync(join(work, "512x512.png"), join(output, "icon.png"));
copyFileSync(join(work, "1024x1024.png"), join(output, "icon-1024.png"));
copyFileSync(join(work, "32x32.png"), join(output, "tray.png"));
copyFileSync(join(work, "32x32.png"), join(output, "tray@2x.png"));

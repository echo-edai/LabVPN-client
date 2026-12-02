#!/usr/bin/env node
/**
 * 准备 sidecar 二进制到 apps/desktop/src-tauri/binaries/。
 *
 * 用法：
 *   node scripts/fetch-sidecars.mjs                 # mihomo + fdu-connect（自动查找/编译）
 *   node scripts/fetch-sidecars.mjs --force         # 强制重新下载 mihomo
 *   node scripts/fetch-sidecars.mjs --helper        # 额外编译 labvpn-helper
 *   node scripts/fetch-sidecars.mjs --helper-only   # 只编译 labvpn-helper，不更新其他 sidecar
 *   node scripts/fetch-sidecars.mjs --check-helper  # 打包前校验 helper 版本
 *   node scripts/fetch-sidecars.mjs --require-fdu   # fdu-connect 缺失时失败（Release 用）
 *
 * 产物（每个都同时存在带/不带 .exe 两个文件名，满足跨平台资源映射）：
 *   binaries/mihomo(.exe)           GPL-3.0，官方 Release
 *   binaries/fdu-connect(.exe)      AGPL-3.0，校内 RVPN（打包，附许可证与源码归档）
 *   binaries/labvpn-helper(.exe)    本仓库特权 helper（--helper）
 *   binaries/wintun.dll             Windows TUN 依赖
 *
 * 安全/合规要点：
 * - 固定上游 commit，应用桌面认证补丁。发布时附带与二进制一致的 AGPL 源码。
 * - 脚本不写入任何用户凭据。
 */
import { createHash } from "node:crypto";
import { execFileSync } from "node:child_process";
import { chmodSync, copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, statSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const ROOT = join(dirname(fileURLToPath(import.meta.url)), "..");
const BIN_DIR = join(ROOT, "apps", "desktop", "src-tauri", "binaries");

/** mihomo / wintun 版本固定，保证可复现 */
const MIHOMO_VERSION = "v1.19.32";
const WINTUN_VERSION = "0.14.1";
const RELEASE_BASE = `https://github.com/MetaCubeX/mihomo/releases/download/${MIHOMO_VERSION}`;

/** fdu-connect 构建基准（AGPL-3.0） */
const FDU_REPO = "AkiraSalvare/fdu-connect";
const FDU_COMMIT = "1cc606fb7a7655328a65eae678f9f9b6e22637bf";
const FDU_BUILD_ID = `${FDU_COMMIT.slice(0, 12)}-labvpn-a1`;
const FDU_PATCH = join(ROOT, "scripts", "fdu-connect.patch");
const FDU_WORK = join(ROOT, "work", "sidecars");
const FDU_ARCHIVE = join(FDU_WORK, `fdu-connect-source-${FDU_BUILD_ID}.tar.gz`);

const args = process.argv.slice(2);
const force = args.includes("--force");
const withHelper = args.includes("--helper");
const requireFdu = args.includes("--require-fdu");

const isWindows = process.platform === "win32";

function log(message) {
  console.log(`[sidecars] ${message}`);
}

function fail(message) {
  console.error(`[sidecars] ❌ ${message}`);
  process.exit(1);
}

function exec(command, commandArgs, options = {}) {
  return execFileSync(command, commandArgs, { stdio: "inherit", ...options });
}

function commandExists(command) {
  try {
    execFileSync(isWindows ? "where" : "which", [command], { stdio: "ignore" });
    return true;
  } catch {
    return false;
  }
}

function expandZip(archive, directory) {
  if (isWindows) {
    // 使用 Windows 自带的 bsdtar，避开旧 PowerShell Archive 的 .NET 重载问题。
    const tar = join(process.env.SystemRoot ?? "C:\\Windows", "System32", "tar.exe");
    exec(tar, ["-xf", archive, "-C", directory]);
  } else {
    exec("unzip", ["-o", archive, "-d", directory]);
  }
}

function sha256(buffer) {
  return createHash("sha256").update(buffer).digest("hex");
}

/**
 * 递归查找匹配后缀的文件（压缩包内部命名与层级可能变化）。
 * preferSegment 用于优先匹配路径片段（例如 wintun 的 `amd64`）。
 */
function findFile(root, suffix, preferSegment) {
  const matches = [];
  const stack = [root];
  while (stack.length > 0) {
    const dir = stack.pop();
    for (const entry of readdirSync(dir, { withFileTypes: true })) {
      const full = join(dir, entry.name);
      if (entry.isDirectory()) {
        stack.push(full);
      } else if (entry.name.toLowerCase().endsWith(suffix)) {
        matches.push(full);
      }
    }
  }
  if (matches.length === 0) return null;
  if (preferSegment) {
    const preferred = matches.find((file) =>
      file.toLowerCase().split(/[\\/]/).includes(preferSegment),
    );
    if (preferred) return preferred;
  }
  return matches.sort()[0];
}

/**
 * 写入某个 sidecar：真实文件使用平台真名，另一个名字写空占位。
 * 这样 tauri.conf.json 的资源映射（同时包含两种名字）在任意平台都能工作。
 */
function installSidecar(baseName, sourcePath, { placeholder = false } = {}) {
  mkdirSync(BIN_DIR, { recursive: true });
  const realName = isWindows ? `${baseName}.exe` : baseName;
  const otherName = isWindows ? baseName : `${baseName}.exe`;
  if (placeholder) {
    writeFileSync(join(BIN_DIR, realName), "");
    writeFileSync(join(BIN_DIR, otherName), "");
    return;
  }
  copyFileSync(sourcePath, join(BIN_DIR, realName));
  if (!isWindows) chmodSync(join(BIN_DIR, realName), 0o755);
  writeFileSync(join(BIN_DIR, otherName), "");
  log(
    `✅ ${realName}（${(statSync(join(BIN_DIR, realName)).size / 1024 / 1024).toFixed(1)} MB）`,
  );
}

async function download(url, destination, { required = true } = {}) {
  log(`下载 ${url}`);
  const response = await fetch(url, { redirect: "follow" });
  if (!response.ok) {
    const message = `下载失败 HTTP ${response.status}: ${url}`;
    if (required) fail(message);
    throw new Error(message);
  }
  const buffer = Buffer.from(await response.arrayBuffer());
  writeFileSync(destination, buffer);
  log(
    `已保存（${(buffer.length / 1024 / 1024).toFixed(1)} MB, sha256=${sha256(buffer).slice(0, 16)}…）`,
  );
  return buffer;
}

function platformMihomoAsset() {
  const platform = process.platform;
  const arch = process.arch;
  if (platform === "darwin") {
    if (arch === "arm64") return { name: `mihomo-darwin-arm64-${MIHOMO_VERSION}.gz`, kind: "gz" };
    if (arch === "x64") return { name: `mihomo-darwin-amd64-${MIHOMO_VERSION}.gz`, kind: "gz" };
  }
  if (platform === "linux") {
    if (arch === "x64") return { name: `mihomo-linux-amd64-${MIHOMO_VERSION}.gz`, kind: "gz" };
    if (arch === "arm64") return { name: `mihomo-linux-arm64-${MIHOMO_VERSION}.gz`, kind: "gz" };
  }
  if (platform === "win32") {
    if (arch === "x64") return { name: `mihomo-windows-amd64-${MIHOMO_VERSION}.zip`, kind: "zip" };
    if (arch === "arm64") return { name: `mihomo-windows-arm64-${MIHOMO_VERSION}.zip`, kind: "zip" };
  }
  fail(`不支持的平台组合：${platform}/${arch}`);
}

async function fetchMihomo() {
  const realPath = join(BIN_DIR, isWindows ? "mihomo.exe" : "mihomo");
  if (existsSync(realPath) && statSync(realPath).size > 0 && !force) {
    log("mihomo 已存在，跳过（--force 可强制更新）");
    return;
  }
  mkdirSync(BIN_DIR, { recursive: true });
  const asset = platformMihomoAsset();
  const archive = join(tmpdir(), asset.name);
  await download(`${RELEASE_BASE}/${asset.name}`, archive);

  if (asset.kind === "gz") {
    exec("gunzip", ["-f", archive]);
    const extracted = archive.replace(/\.gz$/, "");
    installSidecar("mihomo", extracted);
    rmSync(extracted, { force: true });
  } else {
    const outDir = join(tmpdir(), `mihomo-${Date.now()}`);
    mkdirSync(outDir, { recursive: true });
    expandZip(archive, outDir);
    const binary = findFile(outDir, ".exe");
    if (!binary) fail("mihomo 压缩包中没有找到 .exe 文件");
    installSidecar("mihomo", binary);
    rmSync(outDir, { recursive: true, force: true });
    rmSync(archive, { force: true });
  }
}

/** 内置 geodata：mihomo 首启无需联网下载 GeoSite/MMDB（避免 20s+ 启动超时）。 */
async function fetchGeoData() {
  const GEO_BASE = "https://github.com/MetaCubeX/meta-rules-dat/releases/download/latest";
  const assets = [
    { name: "GeoSite.dat", url: `${GEO_BASE}/GeoSite.dat` },
    { name: "geoip.metadb", url: `${GEO_BASE}/geoip.metadb` },
  ];
  for (const asset of assets) {
    const target = join(BIN_DIR, asset.name);
    if (existsSync(target) && statSync(target).size > 0 && !force) {
      log(`${asset.name} 已存在，跳过`);
      continue;
    }
    try {
      await download(asset.url, target, { required: false });
    } catch (error) {
      log(`⚠️ 下载 ${asset.name} 失败（离线？）：${error && error.message ? error.message : error}`);
      log("   mihomo 将退回首次启动时自动下载（可能较慢）");
    }
  }
}

async function fetchWintun() {
  if (!isWindows) {
    writeFileSync(join(BIN_DIR, "wintun.dll"), "");
    return;
  }
  const target = join(BIN_DIR, "wintun.dll");
  if (existsSync(target) && statSync(target).size > 0 && !force) {
    log("wintun.dll 已存在，跳过");
    return;
  }
  const archive = join(tmpdir(), `wintun-${WINTUN_VERSION}.zip`);
  await download(`https://www.wintun.net/builds/wintun-${WINTUN_VERSION}.zip`, archive);
  const outDir = join(tmpdir(), `wintun-${Date.now()}`);
  mkdirSync(outDir, { recursive: true });
  expandZip(archive, outDir);
  const dll = findFile(outDir, "wintun.dll", "amd64");
  if (!dll) fail("wintun 压缩包中没有找到 amd64/wintun.dll");
  copyFileSync(dll, target);
  rmSync(outDir, { recursive: true, force: true });
  rmSync(archive, { force: true });
  log("✅ wintun.dll 就绪");
}

function bundledFduVersion(binary) {
  const env = Object.fromEntries(Object.entries(process.env).filter(
    ([key]) => !key.toUpperCase().startsWith("FDU_CONNECT_"),
  ));
  try {
    return execFileSync(binary, ["--version"], {
      encoding: "utf8",
      stdio: ["ignore", "pipe", "ignore"],
      timeout: 4000,
      env,
    }).trim();
  } catch (error) {
    return String(error.code ?? error.status ?? "unknown");
  }
}

function fetchFduConnect() {
  const name = isWindows ? "fdu-connect.exe" : "fdu-connect";
  if (!force && !requireFdu && bundledFduVersion(join(BIN_DIR, name)).endsWith(`-${FDU_BUILD_ID}`)) {
    log(`fdu-connect ${FDU_BUILD_ID} 已就绪`);
    return true;
  }
  if (!commandExists("go")) {
    if (requireFdu) fail("内置 fdu-connect 需要 Go 1.25.6 或以上");
    log("缺少 Go 工具链，保留本机已有 fdu-connect；托管 aTrust 需要内置版本。");
    for (const file of ["fdu-connect", "fdu-connect.exe"]) {
      const target = join(BIN_DIR, file);
      if (!existsSync(target)) writeFileSync(target, "");
    }
    return false;
  }

  mkdirSync(FDU_WORK, { recursive: true });
  const work = mkdtempSync(join(FDU_WORK, "fdu-build-"));
  const source = join(work, "fdu-connect");
  const binary = join(work, "bin", name);
  try {
    mkdirSync(dirname(binary));
    exec("git", ["init", "--quiet", source]);
    const reference = join(ROOT, "ref", "fdu-connect");
    const origin = existsSync(join(reference, ".git")) ? reference : `https://github.com/${FDU_REPO}.git`;
    exec("git", ["-C", source, "fetch", "--quiet", "--depth=1", origin, FDU_COMMIT]);
    exec("git", ["-C", source, "-c", "core.autocrlf=false", "checkout", "--quiet", "--detach", "FETCH_HEAD"]);
    const normalizedPatch = join(work, "fdu-connect.patch");
    writeFileSync(normalizedPatch, readFileSync(FDU_PATCH, "utf8").replace(/\r\n/g, "\n"));
    exec("git", ["-C", source, "apply", normalizedPatch]);
    exec("go", [
      "build", "-mod=readonly", "-trimpath", "-ldflags", `-s -w -X main.CommitID=${FDU_BUILD_ID}`,
      "-o", binary, ".",
    ], { cwd: source });
    const version = bundledFduVersion(binary);
    if (!version.endsWith(`-${FDU_BUILD_ID}`)) {
      throw new Error(`无法核验新 fdu-connect 的构建版本（${version}）`);
    }
    if (requireFdu || existsSync(FDU_ARCHIVE)) {
      const tarBin = isWindows
        ? join(process.env.SystemRoot ?? "C:\\Windows", "System32", "tar.exe")
        : "tar";
      exec(tarBin, ["-czf", FDU_ARCHIVE, "--exclude=.git", "-C", work, "fdu-connect"]);
    }
    installSidecar("fdu-connect", binary);
    return true;
  } finally {
    try {
      rmSync(work, { recursive: true, force: true, maxRetries: 5, retryDelay: 150 });
    } catch (cleanupErr) {
      log(`⚠️ 清理临时构建目录跳过：${cleanupErr?.message ?? cleanupErr}`);
    }
  }
}

function buildHelper() {
  log("编译 labvpn-helper（release）…");
  const output = exec(
    "cargo",
    ["build", "--locked", "-p", "labvpn-helper", "--release", "--message-format=json-render-diagnostics"],
    { cwd: ROOT, encoding: "utf8", stdio: ["ignore", "pipe", "inherit"], maxBuffer: 16 * 1024 * 1024 },
  );
  // 从 Cargo 实际产物取路径，兼容自定义 CARGO_TARGET_DIR 与目标三元组目录。
  const executable = output.trim().split(/\r?\n/).map((line) => JSON.parse(line)).find(
    (event) => event.reason === "compiler-artifact" && event.target.name === "labvpn-helper" && event.executable,
  )?.executable;
  if (!executable) throw new Error("Cargo 没有返回 labvpn-helper 可执行文件");
  checkHelper(executable);
  installSidecar("labvpn-helper", executable);
}

function checkHelper(path = join(BIN_DIR, isWindows ? "labvpn-helper.exe" : "labvpn-helper")) {
  const { version } = JSON.parse(readFileSync(join(BIN_DIR, "..", "tauri.conf.json"), "utf8"));
  let actual;
  try {
    actual = execFileSync(path, ["--version"], { encoding: "utf8", timeout: 5000 }).trim();
  } catch (error) {
    throw new Error(`无法核验 labvpn-helper（${error.code ?? error.status ?? "unknown"}）；请运行 node scripts/fetch-sidecars.mjs --helper-only`);
  }
  const expected = `labvpn-helper ${version}`;
  if (actual !== expected) {
    throw new Error(`主程序与 helper 版本不一致：预期 ${expected}，实际 ${actual}。请运行 node scripts/fetch-sidecars.mjs --helper-only`);
  }
  log(`已核验 ${expected}`);
}

function writeManifest(fduBuilt) {
  const manifest = {
    mihomo: MIHOMO_VERSION,
    wintun: isWindows ? WINTUN_VERSION : null,
    fduConnect: fduBuilt ? {
      repo: FDU_REPO,
      commit: FDU_COMMIT,
      build: FDU_BUILD_ID,
      license: "AGPL-3.0",
    } : null,
    platform: process.platform,
    arch: process.arch,
    fetchedAt: new Date().toISOString(),
  };
  writeFileSync(join(BIN_DIR, "manifest.json"), JSON.stringify(manifest, null, 2) + "\n");
}

async function main() {
  if (args.includes("--check-helper")) return checkHelper();
  if (args.includes("--helper-only")) return buildHelper();
  log(`平台：${process.platform}/${process.arch}`);
  mkdirSync(BIN_DIR, { recursive: true });
  if (args.includes("--fdu-only")) return fetchFduConnect();
  await fetchMihomo();
  await fetchWintun();
  await fetchGeoData();
  const fduBuilt = fetchFduConnect();
  if (withHelper) buildHelper();
  writeManifest(fduBuilt);
  log("完成 ✅");
}

main().catch((error) => fail(error?.stack ?? String(error)));

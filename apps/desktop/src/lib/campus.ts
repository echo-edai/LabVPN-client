/** 校内 VPN 所属学校。识别方式与内置项的取舍同 Rust 侧 campus.rs、config.rs。 */

import type { CampusVpnProtocol, ProbeTarget } from "@/lib/types";

export type School = "fudan" | "tongji" | "other";

const DOMAINS = { fudan: "fudan.edu.cn", tongji: "tongji.edu.cn" } as const;

const GATEWAYS: Record<School, Partial<Record<CampusVpnProtocol, string>>> = {
  fudan: { atrust: "vpn.fudan.edu.cn", easyconnect: "stuvpn.fudan.edu.cn" },
  tongji: { atrust: "vpn2.tongji.edu.cn" },
  other: {},
};

/** 内置探测目标都在复旦校内；同济与复旦出口同在 202.120.0.0/16，沿用会误判网络位置。 */
const FUDAN_PROBE_HOSTS = ["10.134.140.1", "10.176.52.2", "202.120.224.26", "10.203.8.198"];

export function schoolOf(server: string): School {
  const host = server.trim().toLowerCase();
  const belongsTo = (domain: string) => host === domain || host.endsWith(`.${domain}`);
  if (belongsTo(DOMAINS.fudan)) return "fudan";
  return belongsTo(DOMAINS.tongji) ? "tongji" : "other";
}

/** 学校公布的网关地址；没有已知网关时返回空串。 */
export function gatewayOf(school: School, protocol: CampusVpnProtocol): string {
  return GATEWAYS[school][protocol] ?? "";
}

/** 已知网关使用的协议。 */
export function protocolOf(server: string): CampusVpnProtocol | undefined {
  const host = server.trim().toLowerCase();
  const protocols: CampusVpnProtocol[] = ["atrust", "easyconnect"];
  return protocols.find((protocol) => GATEWAYS[schoolOf(host)][protocol] === host);
}

/** 探测目标对该学校是否生效。 */
export function appliesTo(school: School, target: ProbeTarget): boolean {
  return school !== "tongji" || !FUDAN_PROBE_HOSTS.includes(target.host.trim());
}

/** 当前生效的 Ping 目标。 */
export function pingTargetOf(school: School, targets: ProbeTarget[]): ProbeTarget | undefined {
  return targets.find((target) => target.protocol === "icmp" && appliesTo(school, target));
}

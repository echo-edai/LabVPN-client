/** 校内 VPN 所属学校。识别方式与内置项的取舍同 Rust 侧 campus.rs、config.rs。 */

import type { CampusVpnProtocol, ProbeTarget } from "@/lib/types";

export type School = "fudan" | "tongji" | "other";

const DOMAINS = { fudan: ["fudan.edu.cn"], tongji: ["tongji.edu.cn", "tongji.cn"] };

const GATEWAYS: Record<School, Partial<Record<CampusVpnProtocol, string>>> = {
  fudan: { atrust: "vpn.fudan.edu.cn", easyconnect: "stuvpn.fudan.edu.cn" },
  tongji: { motionpro: "vpn.tongji.cn", atrust: "vpn2.tongji.edu.cn" },
  other: {},
};

/** 各学校可选的协议，第一项为默认。同济的 aTrust 只接受另外开通的账号。 */
const PROTOCOLS: Record<School, CampusVpnProtocol[]> = {
  fudan: ["atrust", "easyconnect"],
  tongji: ["motionpro", "atrust"],
  other: ["atrust", "easyconnect", "motionpro"],
};

export const PROTOCOL_LABELS = {
  easyconnect: "advanced.easyconnect",
  atrust: "advanced.atrust",
  motionpro: "advanced.motionpro",
} as const;

/** 内置探测目标都在复旦校内；同济与复旦出口同在 202.120.0.0/16，沿用会误判网络位置。 */
const FUDAN_PROBE_HOSTS = ["10.134.140.1", "10.176.52.2", "202.120.224.26", "10.203.8.198"];

export function schoolOf(server: string): School {
  const host = server.trim().toLowerCase();
  const belongsTo = (domain: string) => host === domain || host.endsWith(`.${domain}`);
  if (DOMAINS.fudan.some(belongsTo)) return "fudan";
  return DOMAINS.tongji.some(belongsTo) ? "tongji" : "other";
}

/** 该学校可选的协议，第一项为默认。 */
export function protocolsOf(school: School): CampusVpnProtocol[] {
  return PROTOCOLS[school];
}

/** 学校公布的网关地址；没有已知网关时返回空串。 */
export function gatewayOf(school: School, protocol: CampusVpnProtocol): string {
  return GATEWAYS[school][protocol] ?? "";
}

/** 已知网关使用的协议。 */
export function protocolOf(server: string): CampusVpnProtocol | undefined {
  const host = server.trim().toLowerCase();
  const school = schoolOf(host);
  return PROTOCOLS[school].find((protocol) => GATEWAYS[school][protocol] === host);
}

/** 探测目标对该学校是否生效。 */
export function appliesTo(school: School, target: ProbeTarget): boolean {
  return school !== "tongji" || !FUDAN_PROBE_HOSTS.includes(target.host.trim());
}

/** 当前生效的 Ping 目标。 */
export function pingTargetOf(school: School, targets: ProbeTarget[]): ProbeTarget | undefined {
  return targets.find((target) => target.protocol === "icmp" && appliesTo(school, target));
}

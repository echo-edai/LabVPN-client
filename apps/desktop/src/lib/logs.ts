/** 日志页来源切换：校内 VPN 单独一页，便于定位 RVPN 侧问题。 */
export type LogTab = "all" | "vpn" | "conn" | "core" | "engine" | "other";
export type ConnFilter = "all" | "proxy" | "campus" | "direct" | "ssh";

export const CORE_SOURCES = ["vpn", "core", "engine"] as const;

export const CONN_SOURCES: Record<Exclude<ConnFilter, "all">, string> = {
  proxy: "conn-proxy",
  campus: "conn-campus",
  direct: "conn-direct",
  ssh: "conn-ssh",
};

export const sourceLabel = (
  source: string,
  translate: (key: "logs.tabVpn" | "logs.connProxy" | "logs.connCampus" | "logs.connDirect" | "logs.connSsh") => string,
) => {
  const labels: Record<string, string> = {
    vpn: translate("logs.tabVpn"),
    "conn-proxy": translate("logs.connProxy"),
    "conn-campus": translate("logs.connCampus"),
    "conn-direct": translate("logs.connDirect"),
    "conn-ssh": translate("logs.connSsh"),
  };
  return labels[source] ?? source;
};

export const levelColor: Record<string, string> = {
  info: "text-ink-muted",
  warn: "text-[var(--warn)]",
  error: "text-[var(--err)]",
};

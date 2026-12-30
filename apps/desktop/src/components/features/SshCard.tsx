import { ArrowUpRight, Server, TerminalSquare } from "lucide-react";
import { Link } from "react-router-dom";
import { Badge, Card, CardHeader, Row } from "@/components/ui";
import { ROUTES } from "@/lib/constants";
import { useAppStore } from "@/stores/app";
export function SshCard() {
  const t = useAppStore((state) => state.t);
  const config = useAppStore((state) => state.config);
  const ssh = config?.sshProxy;

  return (
    <Card>
      <CardHeader
        title={t("dashboard.sshCard")}
        subtitle={t("logs.ssh")}
        icon={<TerminalSquare size={15} />}
        actions={
          <Badge tone={ssh?.enabled ? "brand" : "muted"}>
            {ssh?.enabled ? t("common.enabled") : t("common.disabled")}
          </Badge>
        }
      />
      {ssh?.enabled ? (
        <>
          <Row label={t("sshCard.server")} value={`${ssh.host}:${ssh.port}`} mono />
          <Row label={t("sshCard.username")} value={ssh.username || "—"} mono />
          <Row
            label={t("sshCard.auth")}
            value={ssh.auth === "password" ? t("setupSsh.password") : t("setupSsh.privateKey")}
          />
          <div className="mt-2 flex flex-wrap gap-1">
            {ssh.routes.slice(0, 4).map((route) => (
              <span key={route.value} className="chip font-mono text-[13px]">
                {route.value}
              </span>
            ))}
            {ssh.routes.length === 0 ? (
              <span className="text-[13px] text-ink-muted">{t("common.notConfigured")}</span>
            ) : null}
          </div>
        </>
      ) : (
        <div className="flex items-center gap-2 py-2 text-[13px] text-ink-muted">
          <Server size={14} />
          {t("setupSsh.skipHint")}
        </div>
      )}
      <div className="mt-3 flex items-center justify-between">
        <Link to={ROUTES.setupSsh} className="text-[13px] text-brand hover:underline">
          {t("nav.setupSsh")} →
        </Link>
        <ArrowUpRight size={13} className="text-ink-muted" />
      </div>
    </Card>
  );
}

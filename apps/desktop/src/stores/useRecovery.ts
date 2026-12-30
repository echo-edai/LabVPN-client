import { useNavigate } from "react-router-dom";
import { hasAccess } from "@/lib/access";
import { ROUTES } from "@/lib/constants";
import { translateFailure, type Failure } from "@/lib/problems";
import { useAppStore } from "./app";

export function useRecovery() {
  const navigate = useNavigate();
  const { repair, requestConnection, engine, config, authorize, system } = useAppStore();
  return (failure: Failure | null) => {
    const action = failure && translateFailure(failure).action;
    if (action === "account") {
      navigate(ROUTES.setupCampus + (failure?.second ? "#account2" : "#account"));
    } else if (action === "campus" || action === "advanced") {
      navigate(ROUTES.setupCampus + (action === "advanced" ? "#advanced" : ""));
    } else if (action === "nodes") {
      navigate(ROUTES.setupSubscription);
    } else if (action === "service") {
      if (failure?.code === "helper_version" && system?.os !== "windows") void authorize("install");
      else requestConnection();
    } else if (action === "settings") {
      navigate(ROUTES.settings);
    } else if (!failure && !engine?.running && config && !hasAccess(config)) {
      navigate(ROUTES.wizard);
    } else {
      navigate(ROUTES.dashboard);
      if ((!failure || action === "connect") && !engine?.running) requestConnection();
      else void repair(failure);
    }
  };
}

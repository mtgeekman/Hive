// The header's auth chip: what Hive's sessions bill, from `claude auth status` as the CLI ran it
// with a session's environment. An API key there wins over the claude.ai login in Hive's
// sessions, even one a terminal `claude` was told to skip, so it is marked.

import type { LoginState } from "../generated/core";

export type AuthChip = { label: string; title: string; key: boolean };

/** The chip for a logged-in CLI, or `null` while the login is unknown or absent. */
export function authChip(login: LoginState): AuthChip | null {
  if (login.kind !== "loggedIn") return null;
  if (login.method === "api_key") {
    const source = login.keySource;
    return {
      label: source ? `API key · ${source}` : "API key",
      title:
        `Hive's sessions bill the API key from ${source ?? "an API key"}, not a claude.ai login. ` +
        "A terminal claude may skip a key you declined there; Hive's sessions use it.",
      key: true,
    };
  }
  if (login.method === "claude.ai") {
    const plan = login.plan;
    return {
      label: plan ? `${plan.charAt(0).toUpperCase()}${plan.slice(1)} plan` : "claude.ai login",
      title: `Hive's sessions use your claude.ai login${plan ? ` (${plan} plan)` : ""}.`,
      key: false,
    };
  }
  return {
    label: login.method ?? "Logged in",
    title: `claude auth status says the CLI is logged in${login.method ? ` by ${login.method}` : ""}.`,
    key: false,
  };
}

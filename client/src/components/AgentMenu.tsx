import { ChevronDown } from "lucide";
import { t } from "nsh/i18n";
import type { AgentReport } from "evomix-native";
import { agents, lookForAgents } from "../store/agents";
import { agent, choose } from "../store/new-session";
import { Button } from "../ui/button";
import { Menu, MenuItem, MenuSeparator } from "../ui/menu";

/** The agent with its version, or why it cannot be used. */
function describe({ agent, status, found, needed }: AgentReport) {
  const name = t(`agents.${agent}`);
  return t(`agentStatus.${status}`, { name, found: found ?? "", needed });
}

/** Who will work in the session. */
export function AgentMenu() {
  const label = () => {
    const chosen = agent();
    return chosen === null ? t("newSession.chooseAgent") : t(`agents.${chosen}`);
  };
  const change = (chosen: AgentReport["agent"]) => {
    // Every agent has models of its own.
    if (chosen !== agent()) choose({ agent: chosen, model: null });
  };
  return (
    <Menu
      trigger={
        <Button label={label()} icon={ChevronDown} iconAtEnd variant="ghost" size="small" />
      }
    >
      <Each of={agents()?.agents ?? []}>
        {(report) => (
          <MenuItem
            label={describe(report())}
            checked={report().agent === agent()}
            disabled={report().status !== "ready"}
            onSelect={() => change(report().agent)}
          />
        )}
      </Each>
      <If when={!agents()}>
        <MenuItem label={t("newSession.looking")} disabled />
      </If>
      <MenuSeparator />
      <MenuItem label={t("newSession.checkAgain")} onSelect={() => void lookForAgents()} />
    </Menu>
  );
}

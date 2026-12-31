import { Text } from "nsh";
import { t } from "nsh/i18n";
import type { AgentReport } from "evomix-native";
import { shortPath } from "../format";
import { agents, lookForAgents } from "../store/agents";
import { agent, folder } from "../store/new-session";
import { Notice } from "../ui/notice";
import type { NoticeProps } from "../ui/notice";

/** What a person has to do outside of EvoMix before any agent can start. */
function obstacle(): Pick<NoticeProps, "title" | "text"> | undefined {
  const { agents: reports, problem } = agents() ?? { agents: [], problem: null };
  if (problem) return { title: t("noAgent.shell"), text: problem.reason ?? undefined };
  if (!agents() || reports.some((report) => report.status === "ready")) return undefined;
  const [first, ...others] = reports;
  if (first?.status === "noVersion" && others.length === 0) {
    const title = t("noAgent.broken", { agent: t(`agents.${first.agent}`) });
    return { title, text: [first.path, first.reason].filter(Boolean).join("\n") };
  }
  const name = ({ agent, needed }: AgentReport) =>
    t("noAgent.needed", { agent: t(`agents.${agent}`), version: needed });
  const names = reports.map(name).join(t("noAgent.and"));
  const install = others.length === 0 ? "noAgent.installIt" : "noAgent.installOne";
  return { title: t("noAgent.title"), text: t(install, { agents: names }) };
}

/** What will happen, or what is missing for it. */
function line() {
  const [where, who] = [folder(), agent()];
  if (where === null) return t("newSession.needsFolder");
  if (who !== null) {
    return t("newSession.works", { agent: t(`agents.${who}`), folder: shortPath(where) });
  }
  return agents() ? t("newSession.needsAgent") : t("newSession.looking");
}

/** Stands below the composer of a new session. */
export function Readiness() {
  const again = { label: t("newSession.checkAgain"), onPress: () => void lookForAgents() };
  return (
    <If
      when={obstacle()}
      else={<Text class="text-center text-sm text-muted-foreground">{line()}</Text>}
    >
      {(found) => (
        <Notice tone="warning" title={found().title} text={found().text} actions={[again]} />
      )}
    </If>
  );
}

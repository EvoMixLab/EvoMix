import { announce, effect } from "nsh";
import { t } from "nsh/i18n";
import type { AgentKind, Problem } from "evomix-native";
import { folderName } from "../format";
import type { DraftBox } from "../store/drafts";
import { Notice } from "../ui/notice";

/** What keeps a text from being sent or stored. It stands above the composer with the text. */
export function DraftNotices(props: { box: DraftBox; agent: AgentKind | null }) {
  return (
    <>
      <If when={props.box.problem()}>
        {(refused) => <Refusal problem={refused()} agent={props.agent} />}
      </If>
      <If when={props.box.isFull()}>
        <Notice tone="warning" title={t("draft.full")} text={t("draft.fullText")} />
      </If>
    </>
  );
}

function Refusal(props: { problem: Problem; agent: AgentKind | null }) {
  const title = () => {
    const { code, path } = props.problem;
    if (code === "folder") return t("refusal.folder", { folder: folderName(path ?? "") });
    if (code === "tooLong") {
      const agent = props.agent === null ? "" : t(`agents.${props.agent}`);
      return t("refusal.tooLong", { agent });
    }
    // The other codes are about the file with the sessions.
    return t(code === "reused" ? "refusal.reused" : "refusal.database");
  };
  const text = () => {
    const { code, reason } = props.problem;
    // macOS has no reason that would help.
    return reason ?? (code === "folder" ? t("refusal.allow") : undefined);
  };
  effect(() => announce(title()));
  return <Notice tone="destructive" title={title()} text={text()} />;
}

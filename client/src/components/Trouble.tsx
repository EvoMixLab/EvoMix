import { RotateCcw } from "lucide";
import { t } from "nsh/i18n";
import type { Row } from "evomix-native";
import { Notice } from "../ui/notice";

/** What went wrong, in one line. A problem has more to say on its other lines. */
export function troubleTitle(row: Row, agent: string) {
  if (row.kind === "ended") return t("session.ended", { agent });
  if (row.kind === "interrupted") return t("session.interrupted", { agent });
  return row.text.split("\n", 1)[0]!;
}

function details(row: Row, agent: string) {
  if (row.kind === "interrupted") return t("session.partDone", { agent });
  if (row.kind === "ended") return [row.exit, row.text].filter(Boolean).join("\n");
  return row.text.slice(troubleTitle(row, agent).length).trim();
}

export interface TroubleProps {
  /** Its kind is "problem", "ended" or "interrupted". */
  row: Row;
  agent: string;
  /** Whether a text is on its way to the host. The next one waits. */
  isSending: boolean;
  onSendAgain?: () => void;
}

/** Something that went wrong in a session. */
export function Trouble(props: TroubleProps) {
  const actions = () => {
    const onPress = props.onSendAgain;
    if (!onPress) return [];
    const label = t("session.sendAgain");
    return [{ label, icon: RotateCcw, loading: props.isSending, onPress }];
  };
  return (
    <Notice
      tone="destructive"
      title={troubleTitle(props.row, props.agent)}
      text={details(props.row, props.agent)}
      actions={actions()}
    />
  );
}

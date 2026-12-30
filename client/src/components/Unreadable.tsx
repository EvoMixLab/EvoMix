import { RotateCcw } from "lucide";
import { t } from "nsh/i18n";
import type { Problem } from "evomix-native";
import { Notice } from "../ui/notice";

/** Stands in the place of a part of the conversation that cannot be read. */
export function Unreadable(props: { problem: Problem; onTryAgain: () => void }) {
  return (
    <Notice
      tone="destructive"
      title={t("session.unreadable")}
      text={props.problem.reason ?? undefined}
      actions={[{ label: t("session.tryAgain"), icon: RotateCcw, onPress: props.onTryAgain }]}
    />
  );
}

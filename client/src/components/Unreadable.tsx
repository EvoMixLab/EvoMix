import { RotateCcw } from "lucide";
import { announce, effect } from "nsh";
import { t } from "nsh/i18n";
import type { Problem } from "evomix-native";
import { Notice } from "../ui/notice";

/** Rows leave and come back while somebody scrolls, but each problem is read aloud once. */
const told = new WeakSet<Problem>();

/** Stands in the place of a part of the conversation that cannot be read. */
export function Unreadable(props: { problem: Problem; onTryAgain: () => void }) {
  effect(() => {
    if (told.has(props.problem)) return;
    told.add(props.problem);
    announce(t("session.unreadable"));
  });
  return (
    <Notice
      tone="destructive"
      title={t("session.unreadable")}
      text={props.problem.reason ?? undefined}
      actions={[{ label: t("session.tryAgain"), icon: RotateCcw, onPress: props.onTryAgain }]}
    />
  );
}

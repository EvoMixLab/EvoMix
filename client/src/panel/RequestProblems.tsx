import { announce, effect, View } from "nsh";
import { t } from "nsh/i18n";
import type { AgentKind, Problem } from "evomix-native";
import { Unreadable } from "../components/Unreadable";
import type { Asked } from "../store/requests";
import { Notice } from "../ui/notice";

/** Why the request cannot be read, and why the answer was not sent. */
export function RequestProblems(props: { asked: Asked; agent: AgentKind }) {
  const { asked } = props;
  // Once a part of it is there, only the whole can be missing.
  const readAgain = () => void asked.read(asked.content() !== undefined);
  const why = ({ code, reason }: Problem) =>
    code === "tooLong"
      ? t("refusal.tooLong", { agent: t(`agents.${props.agent}`) })
      : (reason ?? undefined);
  return (
    <>
      <If when={asked.gap()}>
        {(problem) => (
          <View class="pb-3">
            <Unreadable problem={problem()} onTryAgain={readAgain} />
          </View>
        )}
      </If>
      <If when={asked.failure()}>
        {(problem) => <NotSent why={why(problem())} />}
      </If>
    </>
  );
}

function NotSent(props: { why?: string }) {
  effect(() => announce(t("panel.notSent")));
  return (
    <View class="pb-3">
      <Notice tone="destructive" title={t("panel.notSent")} text={props.why} />
    </View>
  );
}

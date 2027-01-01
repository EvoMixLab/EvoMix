import { announce, effect, View } from "nsh";
import type { Accessor } from "nsh";
import { t } from "nsh/i18n";
import type { Problem } from "evomix-native";
import { Notice } from "../ui/notice";
import { Column } from "./Column";
import { Unreadable } from "./Unreadable";

/** Why the first rows cannot be read. */
export function Gap(props: { gap: Accessor<Problem | null>; onTryAgain: () => void }) {
  return (
    <If when={props.gap()}>
      {(problem) => (
        <View class="pt-3">
          <Column>
            <Unreadable problem={problem()} onTryAgain={props.onTryAgain} />
          </Column>
        </View>
      )}
    </If>
  );
}

/** Why the conversation does not go on. */
export function Loss(props: { problem: Problem; onTryAgain: () => void }) {
  return (
    <View class="pb-3">
      <Column>
        <If
          when={props.problem.code === "unsaved"}
          else={<Unreadable problem={props.problem} onTryAgain={props.onTryAgain} />}
        >
          <Unsaved reason={props.problem.reason} />
        </If>
      </Column>
    </View>
  );
}

function Unsaved(props: { reason: string | null }) {
  effect(() => announce(t("session.notSaved")));
  return (
    <Notice
      tone="destructive"
      title={t("session.notSaved")}
      text={props.reason ?? undefined}
    />
  );
}

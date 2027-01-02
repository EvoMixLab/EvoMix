import { LoaderCircle } from "lucide";
import { Text, View } from "nsh";
import type { InputRef } from "nsh";
import { t } from "nsh/i18n";
import type { AgentKind, SessionState } from "evomix-native";
import type { DraftBox } from "../store/drafts";
import { isAtWork } from "../store/sessions";
import { Composer } from "../ui/composer";
import { Icon } from "../ui/icon";
import { Column } from "./Column";
import { DraftNotices } from "./DraftNotices";

export interface SessionComposerProps {
  box: DraftBox;
  agent: AgentKind;
  state: SessionState;
  isStopping: boolean;
  /** The person has refused something, and the agent waits for what to do instead. */
  isToldToWait: boolean;
  /** The agent itself waits for an answer, and gets the text after it. */
  isAgentWaiting: boolean;
  /** The room above it that nothing needs, or that is missing if it is negative. */
  spare?: number;
  autoFocus?: boolean;
  /** Gets the text field, which can have the keyboard focus. */
  inputRef: (input: InputRef) => void;
  onSend: () => void;
  onStop: () => void;
  /** Page Up or Page Down was pressed in the text field. */
  onPage: (to: "up" | "down") => void;
}

/** Where a person goes on with a session, or stops its agent. */
export function SessionComposer(props: SessionComposerProps) {
  const agent = () => t(`agents.${props.agent}`);
  const label = () => t("session.message", { agent: agent() });
  const placeholder = () =>
    props.isToldToWait ? t("panel.tellInstead", { agent: agent() }) : label();
  return (
    <Column>
      <View class="gap-2 pb-5 pt-1">
        <If when={props.state === "working"}>
          <View class="flex-row items-center gap-2">
            <Icon
              icon={LoaderCircle}
              class="size-4 animate-spin tint-muted-foreground motion-reduce:animate-none"
            />
            <Text class="text-xs text-muted-foreground">{t("session.working")}</Text>
          </View>
        </If>
        <DraftNotices box={props.box} agent={props.agent} />
        <If when={props.isAgentWaiting && props.box.draft()?.text}>
          <Text class="text-xs text-muted-foreground">
            {t("panel.afterAnswer", { agent: agent() })}
          </Text>
        </If>
        <If when={props.box.draft()}>
          {(draft) => (
            <Composer
              label={label()}
              placeholder={placeholder()}
              autoFocus={props.autoFocus}
              inputRef={props.inputRef}
              value={draft().text}
              onChange={(text) => props.box.change({ text })}
              onSend={props.onSend}
              canSend={!props.box.isSending()}
              working={isAtWork(props.state) || props.isStopping}
              stopping={props.isStopping}
              stopHint={t("session.stopHint")}
              onStop={props.onStop}
              onPage={props.onPage}
              spare={props.spare}
            />
          )}
        </If>
      </View>
    </Column>
  );
}

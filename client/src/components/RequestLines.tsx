import { Check, MessageCircleQuestionMark, Minus, X } from "lucide";
import { Text, View } from "nsh";
import { t } from "nsh/i18n";
import type { Reply, RequestLine } from "evomix-native";
import { Icon } from "../ui/icon";
import { answerText, decision, title } from "./request-text";

export interface RequestProps {
  line: RequestLine;
  /** The name of the agent. */
  agent: string;
}

/** A request that belongs to no tool call, with what was decided below it. */
export function RequestRow(props: RequestProps) {
  const isOpen = () => props.line.outcome === null;
  return (
    <View class="gap-1.5">
      <View class="flex-row items-start gap-2 rounded-md border border-border px-3 py-2">
        <Icon
          icon={MessageCircleQuestionMark}
          class={`mt-0.5 size-4 ${isOpen() ? "tint-warning" : "tint-muted-foreground"}`}
        />
        <Text class="flex-1 select-text text-sm text-foreground">
          {title(props.line, props.agent)}
        </Text>
        <If when={isOpen()}>
          <Text class="mt-0.5 text-xs text-muted-foreground">{t("ui.waiting")}</Text>
        </If>
      </View>
      <Decision line={props.line} agent={props.agent} />
    </View>
  );
}

const ICONS = { allowed: Check, refused: X, replied: Check };

/** What was decided about a request, or each question with its answer. */
export function Decision(props: RequestProps) {
  const icon = () => {
    const { outcome } = props.line;
    return outcome !== null && outcome in ICONS ? ICONS[outcome as keyof typeof ICONS] : Minus;
  };
  return (
    <>
      <If when={decision(props.line, props.agent)}>
        {(text) => (
          <View class="flex-row items-start gap-1.5 px-3">
            <Icon icon={icon()} class="mt-px size-3.5 tint-muted-foreground" />
            <Text class="flex-1 select-text text-xs text-muted-foreground">{text()}</Text>
          </View>
        )}
      </If>
      <Each of={props.line.replies}>{(reply) => <Answered reply={reply()} />}</Each>
    </>
  );
}

/** A question with its answer below it. */
function Answered(props: { reply: Reply }) {
  return (
    <View class="px-3">
      <Text class="select-text text-xs text-muted-foreground">{props.reply.question}</Text>
      <Text class="select-text text-sm text-foreground">{answerText(props.reply)}</Text>
    </View>
  );
}

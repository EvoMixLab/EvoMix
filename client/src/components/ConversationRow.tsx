import { computed, Text, View } from "nsh";
import { t } from "nsh/i18n";
import type { Attachment, Row } from "evomix-native";
import { isTrouble } from "../store/conversation";
import type { OpenConversation } from "../store/conversation";
import type { Entry } from "../store/rows";
import { Message } from "../ui/message";
import { Column } from "./Column";
import { RequestRow } from "./RequestLines";
import { SentAttachments } from "./SentAttachments";
import { ToolRow } from "./ToolRow";
import { Trouble } from "./Trouble";

export interface ConversationRowProps {
  /** The list uses one row for many entries, one after the other. */
  entry: Entry;
  conversation: OpenConversation;
  /** The name of the agent. */
  agent: string;
  /** Whether the agent is at work, or on its way out. */
  isBusy: boolean;
  /** Whether the agent still writes this answer. */
  isGrowing: boolean;
  /** Whether a text is on its way to the host. */
  isSending: boolean;
  /** Only where sending the last message again can help. */
  onSendAgain?: () => void;
}

/** One line of a conversation, whatever it is about. */
export function ConversationRow(props: ConversationRowProps) {
  const kind = computed(() => props.entry.kind);
  const row = () => props.entry.row();
  const request = () => (kind() === "request" ? row().requests[0] : undefined);
  return (
    <Column>
      <If when={kind() === "message"}>
        <OwnMessage
          text={row().text}
          attachments={row().attachments}
          onOpenPicture={(attachment) =>
            props.conversation.openLarge(row().attachments, attachment.id)
          }
          mark={props.conversation.mark(row())}
          agent={props.agent}
          isBusy={props.isBusy}
        />
      </If>
      <If when={kind() === "answer"}>
        <Message
          from="agent"
          name={props.agent}
          text={row().text}
          streaming={props.isGrowing}
        />
      </If>
      <If when={kind() === "tool"}>
        <ToolRow row={row()} calls={props.conversation.calls} agent={props.agent} />
      </If>
      <If when={request()}>
        {(line) => <RequestRow line={line()} agent={props.agent} />}
      </If>
      <If when={isTrouble(kind())}>
        <Trouble
          row={row()}
          agent={props.agent}
          isSending={props.isSending}
          onSendAgain={props.onSendAgain}
        />
      </If>
      <If when={kind() === "stopped"}>
        <Text class="text-center text-xs text-muted-foreground">{t("session.stopped")}</Text>
      </If>
    </Column>
  );
}

interface OwnMessageProps {
  text: string;
  attachments: readonly Attachment[];
  onOpenPicture: (attachment: Attachment) => void;
  mark: Row["mark"];
  agent: string;
  isBusy: boolean;
}

/** What the person wrote, and what became of it if the agent does not have it. */
function OwnMessage(props: OwnMessageProps) {
  const waiting = () => (props.isBusy ? "session.waiting" : "session.later");
  const note = () => (props.mark === "blocked" ? "session.blocked" : waiting());
  return (
    <View class="gap-1">
      <Message
        from="you"
        name={t("session.you")}
        text={props.text}
        attachments={
          props.attachments.length > 0 ? (
            <SentAttachments attachments={props.attachments} onOpenPicture={props.onOpenPicture} />
          ) : undefined
        }
      />
      <If when={props.mark}>
        <Text class="text-right text-xs text-muted-foreground">
          {t(note(), { agent: props.agent })}
        </Text>
      </If>
    </View>
  );
}

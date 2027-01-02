import { announce, cleanup, effect, signal, Text, View } from "nsh";
import type { ListRef } from "nsh";
import { t } from "nsh/i18n";
import { Host } from "evomix-native";
import type { SessionSummary } from "evomix-native";
import { canTakeFiles, dropInto } from "../attachment-input";
import { ConversationList } from "../components/ConversationList";
import { LargePicture } from "../components/LargePicture";
import { SessionComposer } from "../components/SessionComposer";
import { SessionHeader } from "../components/SessionHeader";
import { troubleTitle } from "../components/Trouble";
import { takesLong } from "../patience";
import { OpenConversation } from "../store/conversation";
import type { Source } from "../store/conversation";
import { draftOf, storeDrafts } from "../store/drafts";
import type { Draft } from "../store/drafts";
import { isAtWork, isStopping, stopAgent } from "../store/sessions";
import { goToEnd, turnPage } from "../ui/scroll";

export interface ConversationProps {
  /** Always the same one. Another session gets a page of its own. */
  session: SessionSummary;
  source: (session: string) => Source;
  /** The person has just started the session, and may want to write more. */
  hasJustBegun: boolean;
}

/** What was said and done in one session, and how to go on with it. */
export function Conversation(props: ConversationProps) {
  const { id, lastMessage } = props.session;
  const agent = () => t(`agents.${props.session.agent}`);
  const conversation = new OpenConversation(props.source(id), lastMessage, (row) => {
    announce(troubleTitle(row, agent()));
  });
  const box = draftOf(id);
  const isSlow = takesLong(() => conversation.isRead() || conversation.gap() !== null);
  let list: ListRef | undefined;
  const deliver = ({ message, text, attachments }: Draft) =>
    Host.send(
      id,
      message,
      text,
      attachments.map((attachment) => attachment.id),
    );
  const send = async (sending: Promise<boolean>) => {
    goToEnd(list);
    if (await sending) void conversation.follow();
  };

  const dragging = signal(false);
  void conversation.earlier();
  // EvoMix can end after the host has stored a message, and before it has answered.
  effect(() => {
    const sent = box.doubtful();
    if (!sent || !conversation.isRead()) return;
    const hasArrived = conversation.rows.has(sent.message);
    queueMicrotask(() => box.settle(hasArrived));
  });
  cleanup(() => {
    conversation.close();
    void storeDrafts();
  });
  return (
    <View
      class="flex-1"
      onFileDragEnter={() => dragging.set(canTakeFiles(box))}
      onFileDragLeave={() => dragging.set(false)}
      onFileDrop={(dropped) => {
        dragging.set(false);
        dropInto(box, dropped);
      }}
    >
      <SessionHeader session={props.session} />
      <ConversationList
        conversation={conversation}
        agent={agent()}
        isBusy={isAtWork(props.session.state) || isStopping(id)}
        isSending={box.isSending()}
        onSendAgain={(text, attachments) =>
          void send(box.sendAgain(text, attachments, deliver))
        }
        listRef={(node) => (list = node)}
      />
      <If when={isSlow()}>
        <View class="pointer-events-none absolute inset-0 items-center justify-center">
          <Text class="text-sm text-muted-foreground">{t("session.loading")}</Text>
        </View>
      </If>
      <SessionComposer
        box={box}
        agent={props.session.agent}
        state={props.session.state}
        isStopping={isStopping(id)}
        autoFocus={props.hasJustBegun}
        dropHint={dragging() ? t("attachment.drop") : undefined}
        onSend={() => void send(box.send(deliver))}
        onStop={() => void stopAgent(id)}
        onPage={(to) => void turnPage(list, to)}
      />
      <LargePicture conversation={conversation} />
    </View>
  );
}

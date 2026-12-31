import { ArrowDown } from "lucide";
import { announce, computed, effect, List, signal, untracked, View } from "nsh";
import type { ListRef, ScrollEvent, Size } from "nsh";
import { t } from "nsh/i18n";
import type { Problem } from "evomix-native";
import type { OpenConversation } from "../store/conversation";
import type { Rows } from "../store/rows";
import { Button } from "../ui/button";
import { Notice } from "../ui/notice";
import { Column } from "./Column";
import { ConversationRow } from "./ConversationRow";
import { Unreadable } from "./Unreadable";

export interface ConversationListProps {
  conversation: OpenConversation;
  /** The name of the agent. */
  agent: string;
  /** Whether the agent is at work, or on its way out. */
  isBusy: boolean;
  onSendAgain: (text: string) => void;
  listRef: (list: ListRef) => void;
}

/** Everything that was said and done. While its end is in view, it follows what is new. */
export function ConversationList(props: ConversationListProps) {
  const { rows, gap, loss, unanswered } = props.conversation;
  let list: ListRef | undefined;
  const { isFar, scrolled, resized } = watchEnd(rows);
  const earlier = () => void props.conversation.earlier();
  const readOn = () => {
    // What could not be read is read again only when the person says so.
    if (untracked(gap) === null) earlier();
  };
  // Rows that do not fill the screen cannot be scrolled, so nothing else asks for more.
  const fill = async () => {
    const start = await list?.measureScrollPosition();
    if (start?.index === 0 && start.offset <= 0) readOn();
  };
  effect(() => {
    if (rows.all().length > 0) void fill();
  });
  const growing = computed(() => {
    const last = props.isBusy ? rows.all().findLast(({ kind }) => kind !== "message") : undefined;
    return last?.kind === "answer" ? last.number : undefined;
  });
  const sendAgain = (number: number) => {
    const last = props.isBusy ? undefined : unanswered();
    return last?.row === number ? () => props.onSendAgain(last.text) : undefined;
  };
  return (
    <View class="flex-1">
      <List
        ref={(node) => {
          list = node;
          props.listRef(node);
        }}
        class="flex-1"
        // Header and footer have a gap beside them even while they are empty.
        contentClass="gap-3 py-1"
        testID="conversation"
        each={rows.all()}
        keyExtractor={({ number }) => String(number)}
        alignment="bottom"
        estimatedItemSize={64}
        onLayout={() => void fill()}
        onScroll={scrolled}
        onContentSizeChange={resized}
        loadMoreAtStartThreshold={2}
        onLoadMoreAtStart={readOn}
        header={
          <If when={gap()}>
            {(problem) => (
              <View class="pt-3">
                <Column>
                  <Unreadable problem={problem()} onTryAgain={earlier} />
                </Column>
              </View>
            )}
          </If>
        }
        footer={
          <If when={loss()}>
            {(problem) => (
              <Loss problem={problem()} onTryAgain={() => void props.conversation.follow()} />
            )}
          </If>
        }
      >
        {(entry) => (
          <ConversationRow
            entry={entry()}
            conversation={props.conversation}
            agent={props.agent}
            isBusy={props.isBusy}
            isGrowing={growing() === entry().number}
            onSendAgain={sendAgain(entry().number)}
          />
        )}
      </List>
      <If when={isFar()}>
        <View class="pointer-events-box-none absolute inset-x-0 bottom-3 items-center">
          <Button
            label={t("session.toEnd")}
            icon={ArrowDown}
            iconOnly
            variant="outline"
            onPress={() => list?.scrollToEnd()}
          />
        </View>
      </If>
    </View>
  );
}

/** Tells whether the end is more than one screen away. */
function watchEnd(rows: Rows) {
  const isFar = signal(false);
  const first = () => untracked(rows.all)[0]?.number;
  const known = { below: 0, height: 0, content: 0, first: first() };
  const scrolled = ({ offset, contentSize, size }: ScrollEvent) => {
    known.below = contentSize.height - offset.y - size.height;
    known.height = size.height;
    known.content = contentSize.height;
    isFar.set(known.below > known.height);
  };
  const resized = ({ size }: { size: Size }) => {
    const growth = size.height - known.content;
    const isAbove = known.first !== first();
    known.content = size.height;
    known.first = first();
    // At the end the list goes along with what is new.
    if (isAbove || known.below < 2) return;
    known.below += growth;
    isFar.set(known.below > known.height);
  };
  return { isFar, scrolled, resized };
}

/** Why the conversation does not go on. */
function Loss(props: { problem: Problem; onTryAgain: () => void }) {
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

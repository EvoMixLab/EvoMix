import { cleanup, effect, untracked, View } from "nsh";
import type { ViewRef } from "nsh";
import type { SessionSummary } from "evomix-native";
import type { DraftBox } from "../store/drafts";
import type { OpenRequests } from "../store/requests";
import type { Rows } from "../store/rows";
import { FocusHome } from "../ui/focus";
import { Column } from "../components/Column";
import { Request } from "./Request";

export interface RequestPanelProps {
  session: SessionSummary;
  requests: OpenRequests;
  rows: Rows;
  /** What the composer holds. */
  box: DraftBox;
  /** The height between the header and the composer. */
  room: number;
  /** Whether a large picture stands in front of it. */
  isBehindPicture: boolean;
}

/** What an agent asks, between the conversation and the composer: one request at a time. */
export function RequestPanel(props: RequestPanelProps) {
  const { requests, rows, box } = props;
  const focusComposer = FocusHome();
  const titles = new Map<number, ViewRef>();
  const shown = () => {
    const asked = requests.shown();
    return asked ? [asked] : [];
  };
  const passFocus = () => {
    // The next request shows after the one before has gone.
    queueMicrotask(() => {
      const next = untracked(() => requests.shown());
      const title = next && titles.get(next.number);
      if (title) title.focus();
      else focusComposer();
    });
  };
  keepUnsent(requests, box);
  return (
    <Each of={shown()} key={({ number }) => number}>
      {(asked) => {
        const { number } = asked();
        cleanup(() => titles.delete(number));
        return (
          <View class="shrink-0">
            <Column>
              <Request
                asked={asked()}
                requests={requests}
                session={props.session}
                line={rows.request(number)}
                hasMessage={rows.isMessageWaiting()}
                room={props.room}
                isBehindPicture={props.isBehindPicture}
                titleRef={(title) => titles.set(number, title)}
                passFocus={passFocus}
              />
            </Column>
          </View>
        );
      }}
    </Each>
  );
}

/** A reason for a request that has ended without it goes into the composer. */
function keepUnsent(requests: OpenRequests, box: DraftBox) {
  effect(() => {
    const draft = box.draft();
    const unsent = draft ? requests.takeUnsent() : [];
    if (!draft || unsent.length === 0) return;
    const text = [draft.text, ...unsent].filter(Boolean).join("\n");
    queueMicrotask(() => box.change({ text }));
  });
}

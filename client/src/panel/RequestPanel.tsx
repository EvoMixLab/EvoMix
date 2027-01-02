import { cleanup, effect, View } from "nsh";
import type { SessionSummary } from "evomix-native";
import type { DraftBox } from "../store/drafts";
import type { OpenRequests } from "../store/requests";
import type { Rows } from "../store/rows";
import { Column } from "../components/Column";
import { usePanelFocus } from "./panel-focus";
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
  /** Puts that picture away. */
  onUncover: () => void;
}

/** What an agent asks, between the conversation and the composer: one request at a time. */
export function RequestPanel(props: RequestPanelProps) {
  const { requests, rows, box } = props;
  const focus = usePanelFocus(requests, () => props.isBehindPicture);
  const shown = () => {
    const asked = requests.shown();
    return asked ? [asked] : [];
  };
  effect(() => {
    requests.shown();
    queueMicrotask(() => requests.stay());
  });
  effect(() => {
    requests.isInView = !props.isBehindPicture;
  });
  cleanup(() => (requests.isInView = false));
  effect(() => {
    if (!requests.isSought()) return;
    queueMicrotask(() => {
      requests.isSought.set(false);
      props.onUncover();
      focus.passOn();
    });
  });
  keepUnsent(requests, box);
  return (
    <Each of={shown()} key={({ number }) => number}>
      {(asked) => (
        <View class="shrink-0">
          <Column>
            <Request
              asked={asked()}
              requests={requests}
              session={props.session}
              line={rows.request(asked().number)}
              hasMessage={rows.isMessageWaiting()}
              room={props.room}
              isBehindPicture={props.isBehindPicture}
              focus={focus}
            />
          </Column>
        </View>
      )}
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

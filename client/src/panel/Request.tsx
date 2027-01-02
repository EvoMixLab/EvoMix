import { announce, effect, signal, Text, untracked, View } from "nsh";
import { t } from "nsh/i18n";
import type { RequestLine, SessionSummary } from "evomix-native";
import { takesLong } from "../patience";
import type { Asked, OpenRequests } from "../store/requests";
import { isStopping, stopAgent } from "../store/sessions";
import { FocusHome, keysWithin, whenFocusGoes } from "../ui/focus";
import { Scrolled } from "../ui/scrolled";
import type { TurnPage } from "../ui/scrolled";
import { question } from "../components/request-text";
import { useAnswers } from "./answering";
import type { PanelFocus } from "./panel-focus";
import { PanelHead } from "./PanelHead";
import { announcement, title } from "./panel-text";
import { RequestContent } from "./RequestContent";
import { RequestFoot } from "./RequestFoot";
import { RequestProblems } from "./RequestProblems";

/** Between the panel and the composer. */
const GAP = 8;
/** The panel can always be this high, if there is so much room. */
const LEAST = 280;
/** What the composer leaves for it, if it can. */
export const PANEL_ROOM = LEAST + GAP;
/** So much of what is asked stays in view, or a fifth of the room if that is less. */
const LEAST_CONTENT = 96;
/** That an answer was not sent, and the button that leads to the reason. */
const LEAST_PROBLEM = 66;
/** The check boxes give away room only when the content has no more to give. */
const FIRST = 10_000;

export interface RequestProps {
  /** Always the same one. Another request gets a panel of its own. */
  asked: Asked;
  requests: OpenRequests;
  session: SessionSummary;
  /** What the conversation says about it, which is often known before the rest. */
  line?: RequestLine;
  /** Whether a message of the person waits for the agent. */
  hasMessage: boolean;
  /** The height between the header and the composer. */
  room: number;
  /** Whether a large picture stands in front of it. */
  isBehindPicture: boolean;
  /** Where the keyboard focus goes from here. */
  focus: PanelFocus;
}

/** One request of an agent, and what a person can do about it. */
export function Request(props: RequestProps) {
  const { asked, requests, focus } = props;
  const agent = () => t(`agents.${props.session.agent}`);
  const isLarge = signal(false);
  let turn: TurnPage | undefined;
  const titleRef = focus.titleOf(asked.number);
  const session = () => props.session;
  const isBehindPicture = () => props.isBehindPicture;
  const answers = useAnswers({ asked, requests, session, isBehindPicture, focus });
  const name = () => {
    const content = asked.content();
    if (content) return title(content, agent());
    return props.line ? question(props.line, agent()) : t("states.needsAnswer");
  };
  const height = () => {
    const all = Math.max(0, props.room - GAP);
    const most = Math.min(all, Math.max(LEAST, (props.room * 2) / 3));
    return isLarge() ? { height: all } : { maxHeight: most };
  };
  const least = () => {
    // Somebody who writes a reason knows what is asked, and the field needs the room.
    const content = asked.reason() === null ? Math.min(LEAST_CONTENT, props.room / 5) : 0;
    return asked.failure() === null ? content : Math.max(LEAST_PROBLEM, content);
  };
  const held = whenFocusGoes(focus);
  const keys = keysWithin({ pageup: () => turn?.("up"), pagedown: () => turn?.("down") });

  if (!untracked(asked.content)) void asked.read();
  // It shows once, however often its texts are read again.
  const isReadable = () => asked.content() !== undefined;
  tellOnce(isReadable, () => announcement(asked.content()!, agent(), props.session.folder));
  // A problem shows above what is asked, and somebody can have scrolled down.
  effect(() => {
    if (asked.gap() ?? asked.failure()) turn?.("start");
  });
  return (
    <FocusHome.Provider value={focus}>
      <View {...held} style={{ paddingBottom: GAP }}>
        <View
          class="rounded-xl border border-warning/40 bg-card shadow-lg"
          style={height()}
          role="group"
          accessibilityLabel={name()}
          testID="request-panel"
          {...keys}
        >
          <PanelHead
            topic={asked.content()?.topic}
            title={name()}
            titleRef={titleRef}
            place={requests.numbers().indexOf(asked.number) + 1}
            count={requests.numbers().length}
            isLarge={isLarge()}
            onGo={(step) => requests.go(step)}
            onResize={() => isLarge.update((was) => !was)}
          />
          <Scrolled
            shrink={FIRST}
            least={least()}
            contentClass="px-4 pb-3"
            turnRef={(way) => (turn = way)}
          >
            <RequestProblems asked={asked} agent={props.session.agent} />
            <If when={asked.content()} else={<Pending asked={asked} />}>
              {(content) => (
                <View onLayout={answers.laidOut}>
                  <RequestContent
                    request={content()}
                    agent={props.session.agent}
                    folder={props.session.folder}
                    onShowAll={() => void asked.read(true)}
                  />
                </View>
              )}
            </If>
          </Scrolled>
          <RequestFoot
            asked={asked}
            answers={answers}
            agent={props.session.agent}
            folder={props.session.folder}
            hasMessage={props.hasMessage}
            isStopping={isStopping(props.session.id)}
            onStop={() => void stopAgent(props.session.id)}
          />
        </View>
      </View>
    </FocusHome.Provider>
  );
}

function tellOnce(holds: () => boolean, words: () => string) {
  let isTold = false;
  effect(() => {
    if (isTold || !holds()) return;
    isTold = true;
    announce(untracked(words));
  });
}

/** What stands there until the request has been read. */
function Pending(props: { asked: Asked }) {
  const isSlow = takesLong(
    () => props.asked.content() !== undefined || props.asked.gap() !== null,
  );
  return (
    <If when={isSlow()}>
      <Text class="text-sm text-muted-foreground">{t("session.loading")}</Text>
    </If>
  );
}

import { View } from "nsh";
import { Conversation as Reader } from "evomix-native";
import { Gallery } from "../gallery/Gallery";
import { Conversation } from "../pages/Conversation";
import { NewSession } from "../pages/NewSession";
import { Server } from "../pages/Server";
import type { Source } from "../store/conversation";
import { answerQuitting, quitQuestion } from "../store/quitting";
import { renaming } from "../store/renaming";
import { page, problem, session, show } from "../store/sessions";
import { answer, askedAbout } from "../store/trust";
import { OpeningProblem } from "./OpeningProblem";
import { QuitQuestion } from "./QuitQuestion";
import { RenameDialog } from "./RenameDialog";
import { Sidebar } from "./Sidebar";
import { TrustQuestion } from "./TrustQuestion";

export interface ShellProps {
  /** What reads a session. Only a test needs another one. */
  source?: (session: string) => Source;
}

/** What the window shows: every session on the left, and one page beside them. */
export function Shell(props: ShellProps) {
  const source = (session: string) => props.source?.(session) ?? new Reader(session);
  return (
    <If when={problem()} else={<Screens source={source} />}>
      {(found) => <OpeningProblem problem={found()} />}
    </If>
  );
}

function Screens(props: Required<ShellProps>) {
  /** The open session, if the list knows it. */
  const opened = () => {
    const current = page();
    const known = current.name === "session" ? session(current.id) : undefined;
    return known ? [known] : [];
  };
  const hasJustBegun = () => {
    const current = page();
    return current.name === "session" && Boolean(current.hasJustBegun);
  };
  // The list learns of a session a moment after it has begun. Until then nothing should flicker.
  const isNew = () => {
    const { name } = page();
    return name === "new" || (name === "session" && opened().length === 0);
  };
  return (
    <View class="flex-1 flex-row bg-background">
      <Sidebar />
      <View class="flex-1">
        <If when={isNew()}>
          <NewSession />
        </If>
        <Each of={opened()} key={({ id }) => id}>
          {(current) => (
            <Conversation
              session={current()}
              source={props.source}
              hasJustBegun={hasJustBegun()}
            />
          )}
        </Each>
        <If when={page().name === "server"}>
          <Server />
        </If>
        <If when={page().name === "gallery"}>
          <Gallery onBack={() => show({ name: "server" })} />
        </If>
      </View>
      <RenameDialog asked={renaming()} />
      <TrustQuestion asked={askedAbout()} onAnswer={answer} />
      <QuitQuestion asked={quitQuestion()} onAnswer={answerQuitting} />
    </View>
  );
}

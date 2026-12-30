import { View } from "nsh";
import { Gallery } from "../gallery/Gallery";
import { Conversation } from "../pages/Conversation";
import { NewSession } from "../pages/NewSession";
import { Server } from "../pages/Server";
import { page, problem, session, show } from "../store/sessions";
import { OpeningProblem } from "./OpeningProblem";
import { Sidebar } from "./Sidebar";

/** What the window shows: every session on the left, and one page beside them. */
export function Shell() {
  return (
    <If when={problem()} else={<Screens />}>
      {(found) => <OpeningProblem problem={found()} />}
    </If>
  );
}

function Screens() {
  const open = () => {
    const current = page();
    return current.name === "session" ? session(current.id) : undefined;
  };
  return (
    <View class="flex-1 flex-row bg-background">
      <Sidebar />
      <View class="flex-1">
        <If when={page().name === "new"}>
          <NewSession />
        </If>
        <If when={open()}>{(current) => <Conversation session={current()} />}</If>
        <If when={page().name === "server"}>
          <Server />
        </If>
        <If when={page().name === "gallery"}>
          <Gallery onBack={() => show({ name: "server" })} />
        </If>
      </View>
    </View>
  );
}

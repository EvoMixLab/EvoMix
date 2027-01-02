import { View } from "nsh";
import { t } from "nsh/i18n";
import type { Address, Exact, OpenRequest } from "evomix-native";
import { ExactAddress } from "../ui/exact-address";
import { ExactFields } from "../ui/exact-fields";
import { MarkedText } from "../ui/exact-text";
import { Warning } from "../ui/warning";
import { wholePath } from "./file-text";
import { flow, plain, shortName } from "./names";
import { gapOf, Line, says, Shown, Words } from "./parts";
import { PlanContent } from "./PlanContent";
import type { RequestContentProps } from "./RequestContent";

/** What the agent wants to run, read, reach or use. Files have a part of their own. */
export function AboutContent(props: RequestContentProps) {
  // Show All reads a request again, and what it is about stays the same.
  const { topic } = props.request;
  return (
    <>
      <If when={topic === "terminal"}>
        <Line>{t("panel.inTerminal", { agent: t(`agents.${props.agent}`) })}</Line>
      </If>
      <If when={topic === "tool"}>
        <Tool request={props.request} onShowAll={props.onShowAll} />
      </If>
      <If when={props.request.address}>{(address) => <WebAddress address={address()} />}</If>
      <If when={props.request.text}>
        {(text) => {
          if (topic === "read") return <Path path={text()} />;
          if (topic === "plan") {
            return (
              <PlanContent
                text={text()}
                markdown={props.request.markdown}
                onShowAll={props.onShowAll}
              />
            );
          }
          const label = topic === "input" ? topic : "command";
          return <Shown label={t(`panel.${label}`)} text={text()} onShowAll={props.onShowAll} />;
        }}
      </If>
    </>
  );
}

function WebAddress(props: { address: Address }) {
  const parts = () => [props.address.start, props.address.host, props.address.end];
  const original = () => {
    const originals = parts().map((part) => part.original);
    return originals.includes(null) ? null : originals.join("");
  };
  return (
    <ExactAddress
      label={t("panel.address")}
      start={flow(props.address.start)}
      host={flow(props.address.host)}
      end={flow(props.address.end)}
      technical={props.address.technical}
      original={original()}
      hasMarks={parts().some(({ hasMarks }) => hasMarks)}
    />
  );
}

/** What the server says about its tool, and what the tool gets. */
function Tool(props: { request: OpenRequest; onShowAll: () => void }) {
  const owner = () => {
    const { server, tool } = props.request;
    const name = server ?? tool;
    return name ? shortName(name) : "";
  };
  const fields = () =>
    props.request.input.map(({ name, value }) => ({
      // Otherwise it would look as if the value were missing.
      name: plain(value) === "" ? t("panel.emptyDetail", { name: plain(name) }) : plain(name),
      pieces: value.pieces,
      gap: gapOf(value, () => props.onShowAll()),
    }));
  return (
    <>
      <If when={props.request.about}>
        {(about) => <Words>{says(owner(), about())}</Words>}
      </If>
      <If when={props.request.input.length > 0}>
        <ExactFields label={t("panel.fields")} fields={fields()} />
      </If>
    </>
  );
}

function Path(props: { path: Exact }) {
  return (
    <View class="gap-1.5">
      <MarkedText pieces={wholePath(props.path)} />
      <If when={props.path.hasMarks}>
        <Warning message={t("ui.hasHidden")} />
      </If>
    </View>
  );
}

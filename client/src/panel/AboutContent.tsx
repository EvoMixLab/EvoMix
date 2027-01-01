import { View } from "nsh";
import { t } from "nsh/i18n";
import type { Address, Exact, OpenRequest } from "evomix-native";
import { ExactAddress } from "../ui/exact-address";
import { ExactFields } from "../ui/exact-fields";
import { MarkedText } from "../ui/exact-text";
import { Markdown } from "../ui/markdown";
import { Warning } from "../ui/warning";
import { isOutside, outside, pathPieces } from "./file-text";
import { shortName } from "./names";
import { planText } from "./panel-text";
import { gapOf, Line, says, Shown, Words } from "./parts";
import type { RequestContentProps } from "./RequestContent";

/** What the agent wants to run, read, reach or use. Files have a part of their own. */
export function AboutContent(props: RequestContentProps) {
  // Reading a request again never changes what it is about.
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
          if (topic === "read") return <Path path={text()} folder={props.folder} />;
          if (topic === "plan") return <Plan text={text()} onShowAll={props.onShowAll} />;
          const label = topic === "input" ? t("panel.input") : t("panel.command");
          return <Shown label={label} text={text()} onShowAll={props.onShowAll} />;
        }}
      </If>
    </>
  );
}

function WebAddress(props: { address: Address }) {
  const original = () => {
    const { start, host, end } = props.address;
    return [start, host, end].map((part) => part.original ?? "").join("");
  };
  return (
    <ExactAddress
      label={t("panel.address")}
      start={props.address.start.pieces}
      host={props.address.host.pieces}
      end={props.address.end.pieces}
      technical={props.address.technical}
      original={original()}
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
      name: shortName(name),
      pieces: value.pieces,
      gap: gapOf(value, () => props.onShowAll()),
    }));
  return (
    <>
      <If when={props.request.about}>
        {(about) => <Words text={about()}>{says(owner(), about())}</Words>}
      </If>
      <If when={props.request.input.length > 0}>
        <ExactFields label={t("panel.fields")} fields={fields()} />
      </If>
    </>
  );
}

function Path(props: { path: Exact; folder: string }) {
  return (
    <View class="gap-1.5">
      <MarkedText pieces={pathPieces(props.path, props.folder)} />
      <If when={isOutside(props.path, props.folder)}>
        <Warning message={outside(props.folder)} />
      </If>
      <If when={props.path.hasMarks}>
        <Warning message={t("ui.hasHidden")} />
      </If>
    </View>
  );
}

/** A plan shows as people read it, once all of it is there. */
function Plan(props: { text: Exact; onShowAll: () => void }) {
  return (
    <If
      when={props.text.missing > 0}
      else={
        <View class="gap-2">
          <Markdown text={planText(props.text)} />
          <If when={props.text.hasMarks}>
            <Warning message={t("ui.hasHidden")} />
          </If>
        </View>
      }
    >
      <Shown label={t("panel.plan")} text={props.text} onShowAll={props.onShowAll} />
    </If>
  );
}

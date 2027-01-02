import { Text, View } from "nsh";
import type { JSX } from "nsh";
import { t } from "nsh/i18n";
import type { AgentKind, Exact, FileChange, OpenRequest } from "evomix-native";
import { formatCount, size } from "../format";
import { ExactText, MarkedText } from "../ui/exact-text";
import { spokenText } from "../ui/exact-runs";
import { Warning } from "../ui/warning";
import {
  asker,
  circumstances,
  detailText,
  fate,
  fileWarnings,
  hasHidden,
  pathPieces,
  plain,
  rightText,
  unsaidRights,
} from "./panel-text";

export interface RequestContentProps {
  request: OpenRequest;
  agent: AgentKind;
  /** The folder of the session. */
  folder: string;
  /** Reads what is missing in texts that are too long. */
  onShowAll: () => void;
}

/** Everything that a person has to know before they decide. */
export function RequestContent(props: RequestContentProps) {
  const agent = () => t(`agents.${props.agent}`);
  return (
    <View class="gap-2.5">
      <If when={props.request.reason}>
        {(reason) => (
          <Words text={reason()}>{says(asker(props.request, agent()), reason())}</Words>
        )}
      </If>
      <If when={props.request.text}>
        {(text) => <Shown label={t("panel.command")} text={text()} onShowAll={props.onShowAll} />}
      </If>
      <Each of={props.request.files} key="index">
        {(file) => <File file={file()} folder={props.folder} onShowAll={props.onShowAll} />}
      </Each>
      <If when={circumstances(props.request)}>{(words) => <Line>{words()}</Line>}</If>
      <If when={unsaidRights(props.request, props.agent)}>
        {(words) => <Line>{words()}</Line>}
      </If>
      <Each of={props.request.rights} key="index">
        {(right) => <Text class="text-sm text-foreground">{rightText(right())}</Text>}
      </Each>
      <Each of={props.request.details} key="index">
        {(detail) => <Words text={detail().value}>{detailText(detail())}</Words>}
      </Each>
      <If when={hasHidden(props.request)}>
        <Warning message={t("ui.hasHidden")} />
      </If>
    </View>
  );
}

const says = (who: string, words: Exact) => t("panel.says", { who, words: plain(words) });

function Line(props: { children: JSX.Element }) {
  return <Text class="max-w-full text-sm text-muted-foreground">{props.children}</Text>;
}

/** With several lines they get a bar, so that none of them looks like one of EvoMix. */
function Words(props: { text: Exact; children: JSX.Element }) {
  const bar = () => (props.text.lines > 1 ? "border-l-2 border-border pl-2.5" : "");
  return (
    <View class={bar()} testID="agent-words">
      <Line>{props.children}</Line>
    </View>
  );
}

/** A text that the person has to see as it is, also if it is too long to show at once. */
function Shown(props: { label: string; text: Exact; onShowAll: () => void }) {
  const gap = () => {
    const { missing, end } = props.text;
    const message = t("tool.missing", { size: size(missing) });
    return { message, end, onShowAll: () => props.onShowAll() };
  };
  return (
    <If
      when={props.text.missing > 0}
      else={
        <ExactText
          label={props.label}
          pieces={props.text.pieces}
          original={props.text.original}
        />
      }
    >
      <ExactText label={props.label} pieces={props.text.pieces} gap={gap()} />
    </If>
  );
}

interface FileProps {
  file: FileChange;
  folder: string;
  onShowAll: () => void;
}

/** What should happen to one file. */
function File(props: FileProps) {
  const path = () => pathPieces(props.file.path, props.folder);
  const changes = () =>
    t("panel.changes", {
      path: spokenText(path()),
      added: formatCount(props.file.added),
      removed: formatCount(props.file.removed),
    });
  const notCompared = () => {
    const reason = props.file.notCompared;
    return reason && t(`panel.${reason}`);
  };
  return (
    <View class="gap-1.5">
      <View class="flex-row flex-wrap items-center gap-x-3 gap-y-1">
        <MarkedText pieces={path()} />
        <Count file={props.file} />
        <If when={fate(props.file)}>{(words) => <Line>{words()}</Line>}</If>
      </View>
      <Each of={fileWarnings(props.file, props.folder)}>
        {(warning) => <Warning message={warning()} />}
      </Each>
      <If when={notCompared()}>{(reason) => <Line>{reason()}</Line>}</If>
      <If when={props.file.difference.pieces.length > 0}>
        <Shown label={changes()} text={props.file.difference} onShowAll={props.onShowAll} />
      </If>
    </View>
  );
}

/** Such as "+4 −1". */
function Count(props: { file: FileChange }) {
  return (
    <View class="flex-row gap-1.5" accessibilityElementsHidden>
      <If when={props.file.added > 0}>
        <Text class="text-xs text-success">
          {t("panel.added", { count: formatCount(props.file.added) })}
        </Text>
      </If>
      <If when={props.file.removed > 0}>
        <Text class="text-xs text-destructive-text">
          {t("panel.removed", { count: formatCount(props.file.removed) })}
        </Text>
      </If>
    </View>
  );
}

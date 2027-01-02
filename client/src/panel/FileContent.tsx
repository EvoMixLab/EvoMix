import { Text, View } from "nsh";
import { t } from "nsh/i18n";
import type { Exact, FileChange } from "evomix-native";
import { formatCount, shortPath } from "../format";
import { spokenText } from "../ui/exact-runs";
import { MarkedText } from "../ui/exact-text";
import { Warning } from "../ui/warning";
import { fileWarnings, pathPieces } from "./file-text";
import { plain } from "./names";
import { Line, Named, Shown } from "./parts";

export interface FileContentProps {
  file: FileChange;
  /** The folder of the session. */
  folder: string;
  /** Reads what is missing in texts that are too long. */
  onShowAll: () => void;
}

/** What should happen to one file. */
export function FileContent(props: FileContentProps) {
  const path = () => pathPieces(props.file.path, props.folder);
  // Nobody knows then how many lines go, and the new ones alone would look like a small change.
  const isReplaced = () => props.file.kind === "replace";
  const changes = () => {
    if (isReplaced()) return t("panel.newText", { path: spokenText(path()) });
    return t("panel.changes", {
      path: spokenText(path()),
      added: formatCount(props.file.added),
      removed: formatCount(props.file.removed),
    });
  };
  const notCompared = () => {
    const reason = props.file.notCompared;
    return reason && t(`panel.${reason}`);
  };
  return (
    <View class="gap-1.5">
      <View class="flex-row flex-wrap items-center gap-x-3 gap-y-1">
        <Named names={[props.file.path]}>
          <MarkedText pieces={path()} />
        </Named>
        <If when={!isReplaced()}>
          <Count file={props.file} />
        </If>
        <If when={props.file.kind === "create"}>
          <Line>{t("panel.new")}</Line>
        </If>
        <If when={props.file.kind === "delete"}>
          <Line>{t("panel.deleted")}</Line>
        </If>
      </View>
      <Leads to={props.file.leadsTo} />
      <If when={props.file.to}>
        {(to) => (
          <Named names={[to()]}>
            <Line>{t("panel.moved", { path: shortPath(plain(to())) })}</Line>
          </Named>
        )}
      </If>
      <Leads to={props.file.toLeadsTo} />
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

/** Where the place above really is, if there is a link on the way to it. */
function Leads(props: { to: Exact | null }) {
  return (
    <If when={props.to}>
      {(place) => (
        <Named names={[place()]}>
          <Warning message={t("panel.leadsTo", { path: shortPath(plain(place())) })} />
        </Named>
      )}
    </If>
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

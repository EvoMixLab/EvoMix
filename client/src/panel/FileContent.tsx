import { Text, View } from "nsh";
import { t } from "nsh/i18n";
import type { FileChange } from "evomix-native";
import { formatCount } from "../format";
import { spokenText } from "../ui/exact-runs";
import { MarkedText } from "../ui/exact-text";
import { Warning } from "../ui/warning";
import { fate, fileWarnings, leadsTo, pathPieces } from "./file-text";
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
        <If when={fate(props.file)}>
          {(words) => (
            <Named names={[props.file.to]}>
              <Line>{words()}</Line>
            </Named>
          )}
        </If>
      </View>
      <If when={leadsTo(props.file)}>
        {(words) => (
          <Named names={[props.file.leadsTo]}>
            <Warning message={words()} />
          </Named>
        )}
      </If>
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

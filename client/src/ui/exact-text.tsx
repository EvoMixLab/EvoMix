import { Copy } from "lucide";
import { Text, View } from "nsh";
import { t } from "nsh/i18n";
import { Button } from "./button";
import { copy } from "./copy";
import { runs, spokenText } from "./exact-runs";
import type { ExactPiece } from "./exact-runs";
import { whenFocusGoes } from "./focus";
import { Warning } from "./warning";

export const LOOKS = { mark: "rounded-[3px] bg-warning/25", invisible: "invisible" };

export interface ExactGap {
  /** Such as "119 KB are not shown." */
  message: string;
  /** What follows it. */
  end: readonly ExactPiece[];
  onShowAll: () => void;
}

interface ExactTextBase {
  /** Names it for screen readers, such as "Command". */
  label: string;
  pieces: readonly ExactPiece[];
}

/** A text with nothing left out: Copy copies `original`, and without one there is no button. */
interface WholeText extends ExactTextBase {
  gap?: null;
  original?: string | null;
}

/** A text with something left out has no whole original, so it never has a Copy button. */
interface GappedText extends ExactTextBase {
  /** What is left out after the pieces. */
  gap: ExactGap;
  original?: null;
}

export type ExactTextProps = WholeText | GappedText;

/** What an agent wants to run or send, so that nothing in it stays unseen. */
export function ExactText(props: ExactTextProps) {
  const hasHidden = () =>
    [...props.pieces, ...(props.gap?.end ?? [])].some(({ kind }) => kind === "character");
  return (
    <View
      role="group"
      accessibilityLabel={props.label}
      class="flex-row items-start rounded-md border border-border bg-muted"
    >
      <View class="flex-1 gap-2 px-3 py-2">
        <MarkedText pieces={props.pieces} />
        <If when={props.gap}>
          {(gap) => (
            <>
              <ShowAll gap={gap()} />
              <MarkedText pieces={gap().end} />
            </>
          )}
        </If>
        <If when={hasHidden()}>
          <Warning message={t("ui.hasHidden")} />
        </If>
      </View>
      <If when={props.original}>
        {(original) => (
          <Button
            label={t("ui.copy")}
            icon={Copy}
            iconOnly
            variant="ghost"
            size="small"
            class="m-1"
            onPress={() => void copy(original())}
          />
        )}
      </If>
    </View>
  );
}

function ShowAll(props: { gap: ExactGap }) {
  const focus = whenFocusGoes();
  return (
    <View class="flex-row flex-wrap items-center gap-3" {...focus}>
      <Text class="text-xs text-muted-foreground">{props.gap.message}</Text>
      <Button
        label={t("ui.showAll")}
        variant="outline"
        size="small"
        onPress={() => props.gap.onShowAll()}
      />
    </View>
  );
}

/** The text alone, for a rule or a path. */
export function MarkedText(props: { pieces: readonly ExactPiece[] }) {
  return (
    <Text
      // Not selectable: a selection would copy the marks with the text, so only Copy copies it.
      // Without a greatest width, a long line in a row would go on out of sight.
      class="max-w-full select-none font-mono text-sm text-foreground"
      // Otherwise a line that begins with Hebrew or Arabic would go from right to left.
      style={{ writingDirection: "ltr" }}
      accessibilityLabel={spokenText(props.pieces)}
    >
      {runs(props.pieces).map(({ text, look }) =>
        look === "plain" ? text : <Text class={LOOKS[look]}>{text}</Text>,
      )}
    </Text>
  );
}

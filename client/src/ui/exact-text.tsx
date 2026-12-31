import { Copy } from "lucide";
import { Text, View } from "nsh";
import { t } from "nsh/i18n";
import { Button } from "./button";
import { copy } from "./copy";
import { runs, spokenText } from "./exact-runs";
import type { ExactPiece } from "./exact-runs";
import { Warning } from "./warning";

export const LOOKS = { mark: "rounded-[3px] bg-warning/25", invisible: "invisible" };

export interface ExactGap {
  /** Such as "119 KB are not shown." */
  message: string;
  /** What follows it. */
  end: readonly ExactPiece[];
  onShowAll: () => void;
}

export interface ExactTextProps {
  /** Names it for screen readers, such as "Command". */
  label: string;
  pieces: readonly ExactPiece[];
  /** What is left out after the pieces. */
  gap?: ExactGap | null;
  /** What the button copies. Without it, there is no button. */
  original?: string | null;
}

/** What an agent wants to run or send, so that nothing in it stays unseen. */
export function ExactText(props: ExactTextProps) {
  const hasHidden = () =>
    [...props.pieces, ...(props.gap?.end ?? [])].some(({ kind }) => kind === "character");
  // A text with a gap has no whole original to copy, so Copy is never shown for it.
  const copyable = () => (props.gap ? null : props.original);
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
              <View class="flex-row flex-wrap items-center gap-3">
                <Text class="text-xs text-muted-foreground">{gap().message}</Text>
                <Button
                  label={t("ui.showAll")}
                  variant="outline"
                  size="small"
                  onPress={() => gap().onShowAll()}
                />
              </View>
              <MarkedText pieces={gap().end} />
            </>
          )}
        </If>
        <If when={hasHidden()}>
          <Warning message={t("ui.hasHidden")} />
        </If>
      </View>
      <If when={copyable()}>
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

/** The text alone, for a rule or a path. */
export function MarkedText(props: { pieces: readonly ExactPiece[] }) {
  return (
    <Text
      // Not selectable: a selection would copy the marks with the text, so only Copy copies it.
      class="select-none font-mono text-sm text-foreground"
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

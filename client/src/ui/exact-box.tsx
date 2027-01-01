import { Copy } from "lucide";
import { Text, View } from "nsh";
import type { JSX } from "nsh";
import { t } from "nsh/i18n";
import { Button } from "./button";
import { copy } from "./copy";
import { runs } from "./exact-runs";
import type { ExactPiece } from "./exact-runs";
import { Warning } from "./warning";

export const LOOKS = { mark: "rounded-[3px] bg-warning/25", invisible: "invisible" };

export interface ExactBoxProps {
  /** Names it for screen readers, such as "Command". */
  label: string;
  /** What Copy copies. Without it there is no button. */
  original?: string | null;
  /** Everything in it, so that a warning can say that something of it is hidden. */
  pieces: readonly ExactPiece[];
  children: JSX.Element;
}

/** Frames what an agent wants to run or send. */
export function ExactBox(props: ExactBoxProps) {
  const hasHidden = () => props.pieces.some(({ kind }) => kind === "character");
  return (
    <View
      role="group"
      accessibilityLabel={props.label}
      class="flex-row items-start rounded-md border border-border bg-muted"
    >
      <View class="flex-1 gap-2 px-3 py-2">
        {props.children}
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

/** The parts of a line of text, where each mark has its color. */
export const marked = (pieces: readonly ExactPiece[]) =>
  runs(pieces).map(({ text, look }) =>
    look === "plain" ? text : <Text class={LOOKS[look]}>{text}</Text>,
  );

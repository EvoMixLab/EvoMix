import { Copy } from "lucide";
import { Clipboard, Text, View } from "nsh";
import { t } from "nsh/i18n";
import { Button } from "./button";
import { runs, spoken } from "./exact-runs";
import type { ExactPiece } from "./exact-runs";

const LOOKS = { mark: "rounded-[3px] bg-warning/25", hidden: "invisible" };

export interface ExactTextProps {
  /** Names it for screen readers, such as "Command". */
  label: string;
  pieces: readonly ExactPiece[];
  /** Says how much is left out before `end`, such as "119 KB are not shown." */
  gap?: string;
  end?: readonly ExactPiece[];
  onShowAll?: () => void;
  /** What the button copies. Without it, there is no button. */
  original?: string | null;
}

/** What an agent wants to run or send, so that nothing in it stays unseen. */
export function ExactText(props: ExactTextProps) {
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
                <Text class="text-xs text-muted-foreground">{gap()}</Text>
                <Button
                  label={t("ui.showAll")}
                  variant="outline"
                  size="small"
                  onPress={() => props.onShowAll?.()}
                />
              </View>
              <MarkedText pieces={props.end ?? []} />
            </>
          )}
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
            onPress={() => void Clipboard.writeText(original())}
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
      class="select-text font-mono text-sm text-foreground"
      style={{ writingDirection: "ltr" }}
      accessibilityLabel={spoken(props.pieces)}
    >
      {runs(props.pieces).map(({ text, look }) =>
        look === "plain" ? text : <Text class={LOOKS[look]}>{text}</Text>,
      )}
    </Text>
  );
}

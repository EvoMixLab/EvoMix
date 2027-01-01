import { Text, View } from "nsh";
import type { JSX } from "nsh";
import { t } from "nsh/i18n";
import type { Exact } from "evomix-native";
import { size } from "../format";
import { ExactText } from "../ui/exact-text";
import type { ExactGap } from "../ui/exact-text";
import { plain } from "./names";

/** One line that explains something else. */
export function Line(props: { children: JSX.Element }) {
  return <Text class="max-w-full text-sm text-muted-foreground">{props.children}</Text>;
}

/** With several lines they get a bar, so that none of them looks like one of EvoMix. */
export function Words(props: { text: Exact; children: JSX.Element }) {
  const bar = () => (props.text.lines > 1 ? "border-l-2 border-border pl-2.5" : "");
  return (
    <View class={bar()} testID="agent-words">
      <Line>{props.children}</Line>
    </View>
  );
}

/** Such as: Codex: "The registry has to be reached." */
export const says = (who: string, words: Exact) => t("panel.says", { who, words: plain(words) });

/** What is left out of a text that is too long to show at once. */
export const gapOf = ({ missing, end }: Exact, onShowAll: () => void): ExactGap | null =>
  missing > 0 ? { message: t("tool.missing", { size: size(missing) }), end, onShowAll } : null;

export interface ShownProps {
  /** Names it for screen readers, such as "Command". */
  label: string;
  text: Exact;
  /** Reads what is missing. */
  onShowAll: () => void;
}

/** A text that the person has to see as it is, also if it is too long to show at once. */
export function Shown(props: ShownProps) {
  return (
    <If
      when={gapOf(props.text, () => props.onShowAll())}
      else={
        <ExactText
          label={props.label}
          pieces={props.text.pieces}
          original={props.text.original}
        />
      }
    >
      {(gap) => <ExactText label={props.label} pieces={props.text.pieces} gap={gap()} />}
    </If>
  );
}

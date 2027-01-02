import { Text, View } from "nsh";
import type { JSX } from "nsh";
import { t } from "nsh/i18n";
import type { Exact } from "evomix-native";
import { hasBlank, size } from "../format";
import { ExactText } from "../ui/exact-text";
import type { ExactGap } from "../ui/exact-text";
import { plain } from "./names";

/** One line that explains something else. */
export function Line(props: { children: JSX.Element }) {
  return <Text class="max-w-full text-sm text-muted-foreground">{props.children}</Text>;
}

const BAR = "max-w-full border-l-2 border-border pl-2.5";

/** What the agent has said has a bar, so that no line of it looks like one of EvoMix. */
export function Words(props: { children: JSX.Element }) {
  return (
    <View class={BAR} testID="agent-words">
      <Line>{props.children}</Line>
    </View>
  );
}

export interface NamedProps {
  /** What the agent has named in the line. */
  names: readonly (Exact | null)[];
  children: JSX.Element;
}

/** A line with names. One that has blanks could go on like a line of EvoMix, so it gets the bar. */
export function Named(props: NamedProps) {
  const hasBlanks = () => props.names.some((name) => name && hasBlank(plain(name)));
  return (
    <View
      class={hasBlanks() ? BAR : "max-w-full"}
      testID={hasBlanks() ? "agent-words" : undefined}
    >
      {props.children}
    </View>
  );
}

/** Such as: Codex: "The registry has to be reached." */
export const says = (who: string, words: Exact) => t("panel.says", { who, words: plain(words) });

/** What is left out of a text that is too long to show at once. */
export function gapOf({ missing, end, hasMarks }: Exact, onShowAll: () => void): ExactGap | null {
  if (missing === 0) return null;
  return { message: t("tool.missing", { size: size(missing) }), end, hasMarks, onShowAll };
}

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

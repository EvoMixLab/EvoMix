import { Difference as NativeDifference } from "evomix-native";
import { List, Text, View, computed, effect, signal } from "nsh";
import { DifferenceBlock } from "./difference-line";
import { blocksOf, columnsFor, gutterColumns, lineDigits } from "./difference-rows";

/** The probe's width divided by its length is the width of one character in the font of the rows. */
const SAMPLE = "0".repeat(20);

export interface DifferenceProps {
  /** What screen readers call the difference, such as the path of the file. */
  label: string;
  /** The patch of one file, as git writes it. */
  patch: string;
  class?: string;
  /** Called once, when the rows of the patch are first worked out. */
  onReady?: () => void;
}

/** The difference of one file, inline: line numbers, signs, breaks of long lines and marks. */
export function Difference(props: DifferenceProps) {
  const width = signal(0);
  const charWidth = signal(0);
  const digits = computed(() => lineDigits(props.patch));
  const columns = computed(() => {
    if (width() <= 0 || charWidth() <= 0) return 0;
    return columnsFor(width() - gutterColumns(digits()) * charWidth(), charWidth());
  });
  const blocks = computed(() =>
    columns() > 0 ? blocksOf(NativeDifference.rows(props.patch, columns())) : [],
  );
  let announced = false;
  effect(() => {
    if (columns() > 0 && !announced) {
      announced = true;
      props.onReady?.();
    }
  });
  return (
    <View
      role="group"
      accessibilityLabel={props.label}
      class={props.class}
      onLayout={({ bounds }) => width.set(bounds.size.width)}
    >
      <View
        class="self-start h-0 invisible"
        onLayout={({ bounds }) => charWidth.set(bounds.size.width / SAMPLE.length)}
      >
        <Text class="font-mono text-sm">{SAMPLE}</Text>
      </View>
      <List class="flex-1" each={blocks()}>
        {(block) => <DifferenceBlock rows={block()} digits={digits()} charWidth={charWidth()} />}
      </List>
    </View>
  );
}

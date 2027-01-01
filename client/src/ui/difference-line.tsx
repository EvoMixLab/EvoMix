import type { DifferenceRow } from "evomix-native";
import { Text, View, computed, locale } from "nsh";
import { t } from "nsh/i18n";
import { gutterColumns, numberText, signOf } from "./difference-rows";
import { MarkedText } from "./exact-text";

/** Counts in the messages of a difference follow the language, as the rest of the app does. */
const numbers = computed(() => new Intl.NumberFormat(locale()));

export interface DifferenceBlockProps {
  rows: readonly DifferenceRow[];
  digits: number;
  charWidth: number;
}

export function DifferenceBlock(props: DifferenceBlockProps) {
  return (
    <View>
      {props.rows.map((row) => (
        <DifferenceLine row={row} digits={props.digits} charWidth={props.charWidth} />
      ))}
    </View>
  );
}

interface LineProps {
  row: DifferenceRow;
  digits: number;
  charWidth: number;
}

function DifferenceLine(props: LineProps) {
  const unit = props.charWidth;
  const numberWidth = props.digits * unit;
  return (
    <View class="flex-row">
      <View class="flex-row" style={{ width: gutterColumns(props.digits) * unit }}>
        <Text class="font-mono text-sm text-right text-muted-foreground" style={{ width: numberWidth }}>
          {numberText(props.row.old)}
        </Text>
        <Text class="font-mono text-sm text-right text-muted-foreground" style={{ width: numberWidth }}>
          {numberText(props.row.new)}
        </Text>
        <Text class="font-mono text-sm" style={{ width: 2 * unit }}>
          {signOf(props.row.kind)}
        </Text>
      </View>
      <View class="flex-1">
        <Content row={props.row} />
      </View>
    </View>
  );
}

function Content(props: { row: DifferenceRow }) {
  const { row } = props;
  if (row.kind === "gap") return <Note text={gapText(row.count)} />;
  if (row.kind === "cut") return <Note text={cutText(row.count)} />;
  if (row.kind === "noLineBreak") return <Note text={t("difference.noLineBreak")} />;
  return <MarkedText pieces={row.pieces} />;
}

function Note(props: { text: string }) {
  return <Text class="text-xs text-muted-foreground">{props.text}</Text>;
}

function gapText(count: number): string {
  if (count === 1) return t("difference.gap.one");
  return t("difference.gap.many", { count: numbers().format(count) });
}

function cutText(count: number): string {
  if (count === 1) return t("difference.cut.one");
  return t("difference.cut.many", { count: numbers().format(count) });
}

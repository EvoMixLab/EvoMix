import { Text, View } from "nsh";
import { t } from "nsh/i18n";
import { Button } from "./button";
import { ExactBox, marked } from "./exact-box";
import { spokenText } from "./exact-runs";
import type { ExactPiece } from "./exact-runs";
import { whenFocusGoes } from "./focus";

export interface ExactGap {
  /** Such as "119 KB are not shown." */
  message: string;
  /** What follows it. */
  end: readonly ExactPiece[];
  /** Whether something in it gets a mark once it shows. */
  hasMarks?: boolean;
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
  return (
    <ExactBox label={props.label} original={props.original} hasMarks={isMarked(props)}>
      <GappedPieces pieces={props.pieces} gap={props.gap} />
    </ExactBox>
  );
}

export interface GappedPiecesProps {
  pieces: readonly ExactPiece[];
  /** What is left out after the pieces. */
  gap?: ExactGap | null;
}

/** Whether a text has characters that nobody would see without their marks, also in its gap. */
export const isMarked = ({ pieces, gap }: GappedPiecesProps) =>
  Boolean(gap?.hasMarks) ||
  [...pieces, ...(gap?.end ?? [])].some(({ kind }) => kind === "character");

/** A text that can have a gap, with the button that closes it. */
export function GappedPieces(props: GappedPiecesProps) {
  return (
    <>
      <MarkedText pieces={props.pieces} />
      <If when={props.gap}>
        {(gap) => (
          <>
            <ShowAll message={gap().message} onPress={() => gap().onShowAll()} />
            <MarkedText pieces={gap().end} />
          </>
        )}
      </If>
    </>
  );
}

export interface ShowAllProps {
  /** Says that something is missing. */
  message: string;
  onPress: () => void;
}

/** The button for what is too long to show at once. */
export function ShowAll(props: ShowAllProps) {
  const focus = whenFocusGoes();
  return (
    <View class="flex-row flex-wrap items-center gap-3" {...focus}>
      <Text class="text-xs text-muted-foreground">{props.message}</Text>
      <Button label={t("ui.showAll")} variant="outline" size="small" onPress={props.onPress} />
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
      {marked(props.pieces)}
    </Text>
  );
}

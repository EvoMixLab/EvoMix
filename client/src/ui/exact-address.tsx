import { Text } from "nsh";
import { ExactBox, marked } from "./exact-box";
import { spokenText } from "./exact-runs";
import type { ExactPiece } from "./exact-runs";

export interface ExactAddressProps {
  /** Names it for screen readers, such as "Address". */
  label: string;
  /** What stands before the host, such as "https://". */
  start: readonly ExactPiece[];
  /** Who is behind the address. */
  host: readonly ExactPiece[];
  end: readonly ExactPiece[];
  /** The host as computers write it, if its letters look like those of another one. */
  technical?: string | null;
  original?: string | null;
  /** Whether something in it is marked, also in a part that is left out. */
  hasMarks: boolean;
}

/** A web address, or a host alone. The host stands out, because it decides who gets what is sent. */
export function ExactAddress(props: ExactAddressProps) {
  const pieces = () => [...props.start, ...props.host, ...props.end];
  return (
    <ExactBox label={props.label} original={props.original} hasMarks={props.hasMarks}>
      <Text
        class="select-none font-mono text-sm text-muted-foreground"
        style={{ writingDirection: "ltr" }}
        accessibilityLabel={spokenText(pieces())}
      >
        {marked(props.start)}
        <Text class="font-semibold text-foreground">{marked(props.host)}</Text>
        {marked(props.end)}
      </Text>
      <If when={props.technical}>
        <Text class="font-mono text-sm text-foreground">{props.technical}</Text>
      </If>
    </ExactBox>
  );
}

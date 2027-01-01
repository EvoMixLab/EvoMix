import { Text, View } from "nsh";

/** What a check box and an option of a group say. */
export interface ChoiceTextProps {
  label: string;
  /** Explains the label, one line of text each. */
  details?: readonly string[];
}

export function ChoiceText(props: ChoiceTextProps) {
  return (
    <View class="shrink gap-0.5">
      <Text class="text-sm text-foreground">{props.label}</Text>
      <Each of={props.details ?? []}>
        {(line) => <Text class="text-xs text-muted-foreground">{line()}</Text>}
      </Each>
    </View>
  );
}

/** What screen readers say after the label. */
export function spokenDetails(details?: readonly string[]): string | undefined {
  return details?.join(" ") || undefined;
}

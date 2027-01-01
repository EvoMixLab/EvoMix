import type { IconNode } from "lucide";
import { Text, View } from "nsh";
import { Icon } from "./icon";

/** A note below a tool call that says how its decision went, such as a refusal. */
export function DecisionNote(props: { icon: IconNode; text: string }) {
  return (
    <View class="flex-row items-center gap-1.5 px-3">
      <Icon icon={props.icon} class="size-3.5 tint-muted-foreground" />
      <Text class="flex-1 text-sm text-muted-foreground">{props.text}</Text>
    </View>
  );
}

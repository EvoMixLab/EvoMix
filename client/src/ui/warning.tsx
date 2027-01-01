import { TriangleAlert } from "lucide";
import { Text, View } from "nsh";
import { Icon } from "./icon";

/** One sentence below what it is about. */
export function Warning(props: { message: string }) {
  return (
    <View class="flex-row items-center gap-1.5">
      <Icon icon={TriangleAlert} class="size-3.5 tint-warning" />
      <Text class="flex-1 text-xs text-foreground">{props.message}</Text>
    </View>
  );
}

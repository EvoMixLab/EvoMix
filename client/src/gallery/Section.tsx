import { Text, View } from "nsh";
import type { JSX } from "nsh";

export function Section(props: { title: string; children: JSX.Element }) {
  return (
    <View class="gap-3">
      <Text class="text-lg font-semibold text-foreground">{props.title}</Text>
      {props.children}
    </View>
  );
}

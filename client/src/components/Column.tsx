import { View } from "nsh";
import type { JSX } from "nsh";

/** Keeps the lines of a conversation short enough to read, however wide the window is. */
export function Column(props: { children: JSX.Element }) {
  return (
    <View class="items-center px-6">
      <View class="w-full max-w-3xl">{props.children}</View>
    </View>
  );
}

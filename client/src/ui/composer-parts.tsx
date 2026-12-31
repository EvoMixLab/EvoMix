import { cleanup, Scroll, Text, View } from "nsh";
import type { JSX } from "nsh";

/**
 * What goes with the text of a composer: at most two and a half rows, so that people see that
 * there are more. The padding is the room for a focus ring at the edge.
 */
export function Above(props: { children: JSX.Element; onFocusLost: () => void }) {
  // A view that goes away with the focus does not tell that it has lost it.
  let hasFocus = false;
  cleanup(() => {
    if (hasFocus) props.onFocusLost();
  });
  return (
    <Scroll
      class="mx-2.5 mt-2.5 max-h-39.5"
      contentClass="flex-row flex-wrap gap-2 p-0.5"
      testID="composer-above"
      onFocusIn={() => (hasFocus = true)}
      onFocusOut={() => (hasFocus = false)}
    >
      {props.children}
    </Scroll>
  );
}

export function DropHint(props: { text: string }) {
  return (
    <View
      class="absolute inset-0 items-center justify-center rounded-lg border-2 border-dashed border-ring bg-background/90 p-3"
      role="alert"
      accessibilityLabel={props.text}
    >
      <Text class="text-sm font-medium text-foreground">{props.text}</Text>
    </View>
  );
}

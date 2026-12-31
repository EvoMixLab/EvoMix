/** A line that begins from right to left, with and without a hidden mark that turns it around. */
import { mount, signal, View } from "nsh";
import { Window } from "nsh/desktop";
import { Button } from "./button";
import { MarkedText } from "./exact-text";

const LINE = "\u05e9\u05dc\u05d5\u05dd one 2";

mount(() => {
  const isMarked = signal(false);
  const text = () => (isMarked() ? `\u200e${LINE}` : LINE);
  return (
    <Window id="main">
      <View class="flex-1 gap-3 bg-background p-4">
        <Button label="Switch" onPress={() => isMarked.update((marked) => !marked)} />
        <MarkedText pieces={[{ kind: "text", text: text(), count: 1 }]} />
      </View>
    </Window>
  );
});

/** A terminal with 200 by 50 cells below two buttons, for the test next to it. */
import { ShellTerminal } from "evomix-native";
import { mount, signal, Text, View } from "nsh";
import { Window } from "nsh/desktop";
import { Button } from "../src/ui/button";

mount(() => {
  const presses = signal(0);
  const isOpen = signal(true);
  const times = signal<number[]>([]);
  let pressed = 0;
  const toggle = () => {
    pressed = performance.now();
    isOpen.set(!isOpen());
  };
  return (
    <Window id="main">
      <View class="flex-1 bg-background">
        <View class="flex-row items-center">
          <Button label={`Pressed ${presses()} times`} onPress={() => presses.set(presses() + 1)} />
          <Button label={isOpen() ? "Close" : "Open"} onPress={toggle} />
          <Text>{`Drawn after ${times().join(", ")} ms`}</Text>
        </View>
        <View class="h-[718px] w-[1462px]">
          <ShellTerminal
            label="Terminal"
            open={isOpen()}
            onDrawn={() => times.set([...times(), Math.round(performance.now() - pressed)])}
          />
        </View>
      </View>
    </Window>
  );
});

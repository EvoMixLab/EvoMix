/** A list that is asked for two moves at once, as by keys that had to wait. */
import { List, mount, Text, View } from "nsh";
import type { ListRef } from "nsh";
import { Window } from "nsh/desktop";
import { Button } from "./button";
import { goToEnd, turnPage } from "./scroll";

const ROWS = Array.from({ length: 60 }, (_, index) => `Row ${index + 1}`);

mount(() => {
  let list: ListRef | undefined;
  const up = () => void turnPage(list, "up");
  const upTwice = () => {
    up();
    up();
  };
  const upAndToEnd = () => {
    up();
    goToEnd(list);
  };
  return (
    <Window id="main">
      <View class="flex-1 bg-background">
        <List
          ref={(node) => (list = node)}
          class="flex-1"
          each={ROWS}
          keyExtractor={(row) => row}
          alignment="bottom"
          estimatedItemSize={40}
        >
          {(row) => <Text class="h-10">{row()}</Text>}
        </List>
        <Button label="Up" onPress={up} />
        <Button label="Up twice" onPress={upTwice} />
        <Button label="Up and to the end" onPress={upAndToEnd} />
      </View>
    </Window>
  );
});

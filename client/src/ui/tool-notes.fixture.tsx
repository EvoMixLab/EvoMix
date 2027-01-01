/** Tool calls with a note, closed and open, which the tests of the notes need. */
import { X } from "lucide";
import { mount, signal, Text, View } from "nsh";
import { Window } from "nsh/desktop";
import { Button } from "./button";
import { DecisionNote } from "./decision-note";
import { ToolCall } from "./tool-call";

mount(() => (
  <Window id="main">
    <View class="gap-3 bg-background p-4">
      <Noted />
      <Open />
    </View>
  </Window>
));

/** A closed call whose note gives a reason, which shows once the screen says so. */
function Noted() {
  const says = signal(false);
  return (
    <View class="gap-2">
      <ToolCall
        name="Install packages"
        status="refused"
        open={false}
        onOpenChange={() => {}}
        notesSayMore={says()}
        notes={<DecisionNote icon={X} text="You refused this: We use pnpm here" />}
      >
        <Text class="text-foreground">Noted text</Text>
      </ToolCall>
      <Button label="Say more" onPress={() => says.set(true)} />
    </View>
  );
}

/** An open call whose note shows without the flag. */
function Open() {
  return (
    <ToolCall
      name="Read files"
      status="refused"
      open
      onOpenChange={() => {}}
      notes={<DecisionNote icon={X} text="You refused this." />}
    >
      <Text class="text-foreground">Open text</Text>
    </ToolCall>
  );
}

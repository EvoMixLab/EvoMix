/** What the gallery does not show and the tests of the controls need. */
import { mount, signal, Text, View } from "nsh";
import { Window } from "nsh/desktop";
import { Button } from "./button";
import { Dialog } from "./dialog";
import { Message } from "./message";
import { Tabs } from "./tabs";
import { TextField } from "./text-field";

const LONG = "A label that is far too long for the button it is in";
const LINES = Array.from({ length: 40 }, (_unused, line) => `Line ${line + 1}`).join("\n");
const MARKDOWN = [
  "[guide](https://example.com/guide) and [chat](slack://open)",
  "![a chart](https://example.com/chart.png)",
  "Add PATH=$PATH:$HOME/bin to your shell.",
  "Wrap it in <div> and run it again.",
].join("\n\n");

mount(() => (
  <Window id="main">
    <View class="flex-1 gap-3 bg-background p-4">
      <LongDialog />
      <Loading />
      <Relabelled />
      <View class="w-40">
        <Button label={LONG} />
      </View>
      <Message from="agent" name="Agent" text={MARKDOWN} />
    </View>
  </Window>
));

function LongDialog() {
  const open = signal(false);
  return (
    <>
      <Button label="Show a long dialog" onPress={() => open.set(true)} />
      <Dialog
        open={open()}
        onOpenChange={(next) => open.set(next)}
        title="Long"
        actions={<Button label="Close" onPress={() => open.set(false)} />}
      >
        <Text class="text-foreground">{LINES}</Text>
      </Dialog>
    </>
  );
}

function Loading() {
  const loading = signal(false);
  const pressed = signal("");
  return (
    <View class="gap-2">
      <TextField label="Before" value="" onChange={() => {}} />
      <Button label="Load" loading={loading()} onPress={() => loading.set(true)} />
      <Button label="After" onPress={() => pressed.set("Pressed After")} />
      <View onPress={() => pressed.set("Pressed the row")}>
        <Button label="Busy" loading />
      </View>
      <Text class="text-foreground">{pressed()}</Text>
    </View>
  );
}

function Relabelled() {
  const picked = signal<"one" | "two">("one");
  const tabs = () =>
    [
      { value: "one", label: `One, ${picked()} picked` },
      { value: "two", label: `Two, ${picked()} picked` },
    ] as const;
  return (
    <View class="gap-2">
      <TextField label="Before tabs" value="" onChange={() => {}} />
      <Tabs
        label="Relabelled"
        tabs={tabs()}
        value={picked()}
        onChange={(next) => picked.set(next)}
      />
      <Text class="text-foreground">{`Picked ${picked()}`}</Text>
    </View>
  );
}

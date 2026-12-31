/** What the gallery does not show and the tests of the controls need. */
import { Ellipsis } from "lucide";
import { mount, signal, Text, View } from "nsh";
import { Window } from "nsh/desktop";
import { Button } from "./button";
import { Checkbox } from "./checkbox";
import { Composer } from "./composer";
import { Dialog } from "./dialog";
import { ExactText } from "./exact-text";
import { Menu, MenuItem } from "./menu";
import { Message } from "./message";
import { RadioGroup } from "./radio-group";
import { Tabs } from "./tabs";
import { TextField } from "./text-field";
import { ToolCall } from "./tool-call";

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
      <View class="flex-row items-start gap-3">
        <Held />
        <Fixed />
      </View>
      <FolderComposer />
      <IconMenu />
      <Gapped label="Gapped" original={null} />
      <Gapped label="Gap with original" original="head and tail of the original" />
    </View>
  </Window>
));

function Gapped(props: { label: string; original: string | null }) {
  return (
    <ExactText
      label={props.label}
      pieces={[{ kind: "text", text: "head", count: 1 }]}
      gap={{
        message: "9 KB are not shown.",
        end: [{ kind: "text", text: "tail", count: 1 }],
        onShowAll: () => {},
      }}
      original={props.original}
    />
  );
}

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

/** Tool calls the screen holds open or shut: a press alone must not change them. */
function Held() {
  return (
    <View class="flex-1 gap-2">
      <ToolCall name="Held open" status="done" open onOpenChange={() => {}}>
        <Text class="text-foreground">Held open text</Text>
      </ToolCall>
      <ToolCall name="Held closed" status="done" open={false} onOpenChange={() => {}}>
        <Text class="text-foreground">Held closed text</Text>
      </ToolCall>
    </View>
  );
}

/** Fields and choices that nobody can change, whatever is pressed. */
function Fixed() {
  return (
    <View class="flex-1 gap-2">
      <Checkbox label="Held checked" checked onChange={() => {}} />
      <RadioGroup
        label="Decided"
        options={[
          { value: "this", label: "This one" },
          { value: "other", label: "Not this one" },
        ]}
        value="this"
        onChange={() => {}}
        disabled
      />
      <TextField label="Private key" value="" secret multiline onChange={() => {}} />
    </View>
  );
}

/** An icon button that opens a menu, as the header of a conversation does. */
function IconMenu() {
  const chosen = signal("");
  return (
    <View class="flex-row items-center gap-2">
      <Menu trigger={<Button label="More" icon={Ellipsis} iconOnly variant="ghost" />}>
        <MenuItem label="Show in Finder" onSelect={() => chosen.set("Shown in Finder")} />
      </Menu>
      <Text class="text-foreground">{chosen()}</Text>
    </View>
  );
}

function FolderComposer() {
  const chosen = signal(false);
  const draft = signal("");
  const sent = signal("");
  return (
    <View class="gap-2">
      <Button label="Choose Folder" variant="outline" onPress={() => chosen.set(true)} />
      <Composer
        label="Message for a new folder"
        value={draft()}
        canSend={chosen()}
        onChange={(value) => draft.set(value)}
        onSend={() => sent.set("folder sent")}
      />
      <Text class="text-foreground">{sent()}</Text>
    </View>
  );
}

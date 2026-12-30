/** Long texts in a narrow column, as commands, file names and translations make them. */
import { mount, signal, View } from "nsh";
import { Window } from "nsh/desktop";
import { Button } from "./button";
import { Dialog } from "./dialog";
import { Message } from "./message";
import { ToolCall, ToolText } from "./tool-call";

const COMMAND =
  "cargo clippy --all-targets --manifest-path client/ext/native/Cargo.toml -- -D warnings";
const ANSWER = `One line.\n\n# Heading\n\n- One item\n\n> One quote\n\n#### Small heading\n\n- [ ] One task\n\n> [!WARNING]\n> One warning\n\n| File | State |\n|---|---|\n| src/main.rs | Ready |\n\n\`\`\`sh\necho ok\necho two\n\`\`\`\n\n\`\`\`sh\n${COMMAND}\n\`\`\``;
const ACTIONS = [
  "Abbrechen und zurück",
  "Änderungen verwerfen",
  "Save this session and start a new one with the changes that were made",
];

mount(() => (
  <Window id="main">
    <View class="flex-1 gap-3 bg-background p-4">
      <View class="w-90 gap-3" testID="column">
        <Message from="agent" name="Agent" text={ANSWER} />
        <Message from="you" name="You" text={"x".repeat(160)} />
        <ToolCall
          name="mcp__design-systems__list_all_components_and_more"
          status="failed"
          open={false}
          onOpenChange={() => {}}
        >
          <ToolText text="No output." />
        </ToolCall>
        <View testID="code-one">
          <Message from="agent" name="Agent" text={"```\necho ok\n```"} />
        </View>
        <View testID="code-two">
          <Message from="agent" name="Agent" text={"```\necho ok\necho two\n```"} />
        </View>
      </View>
      <LongActions />
    </View>
  </Window>
));

function LongActions() {
  const asking = signal(false);
  return (
    <>
      <Button label="Ask" onPress={() => asking.set(true)} />
      <Dialog
        open={asking()}
        onOpenChange={(next) => asking.set(next)}
        title="Changes"
        actions={
          <Each of={ACTIONS}>{(label) => <Button label={label()} variant="outline" />}</Each>
        }
      />
    </>
  );
}

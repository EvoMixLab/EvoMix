/** Long texts in a narrow column, as commands, file names and translations make them. */
import { X } from "lucide";
import { mount, signal, View } from "nsh";
import { Window } from "nsh/desktop";
import { Button } from "./button";
import { Checkbox } from "./checkbox";
import { DecisionNote } from "./decision-note";
import { Dialog } from "./dialog";
import { ExactText } from "./exact-text";
import { Message } from "./message";
import { RadioGroup } from "./radio-group";
import { ToolCall, ToolText } from "./tool-call";

const COMMAND =
  "cargo clippy --all-targets --manifest-path client/ext/native/Cargo.toml -- -D warnings";
const ANSWER = `One line.\n\n# Heading\n\n- One item\n\n> One quote\n\n#### Small heading\n\n- [ ] One task\n\n> [!WARNING]\n> One warning\n\n| File | State |\n|---|---|\n| src/main.rs | Ready |\n\n\`\`\`sh\necho ok\necho two\n\`\`\`\n\n\`\`\`sh\n${COMMAND}\n\`\`\``;
const FOLDER =
  "/Users/ada/Library/Mobile_Documents/archive_of_everything_since_2019/notes_and_drafts";
const ACTIONS = [
  "Abbrechen und zurück",
  "Änderungen verwerfen",
  "Save this session and start a new one with the changes that were made",
];
const REFUSAL = "You refused this: the agent wanted to run npm install in this folder, which uses pnpm";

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
      <LongChoices />
      <LongActions />
    </View>
  </Window>
));

/** Beside the column, because the window ends below it. */
function LongChoices() {
  return (
    <View class="absolute top-4 left-100 w-90 gap-3" testID="choices">
      <Checkbox
        label={`Allow changes in ${FOLDER} until this session ends`}
        details={[COMMAND, "Also for subagents."]}
        checked={false}
        onChange={() => {}}
      />
      <RadioGroup
        label="Where"
        options={[
          { value: "long", label: `Only in ${FOLDER}`, details: [COMMAND] },
          { value: "short", label: "Everywhere" },
        ]}
        value={null}
        onChange={() => {}}
      />
      <ExactText
        label="Command"
        pieces={[{ kind: "text", text: `ls ${FOLDER}`, count: 1 }]}
        original={`ls ${FOLDER}`}
      />
      <DecisionNote icon={X} text={REFUSAL} />
    </View>
  );
}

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

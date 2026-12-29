/** What changes while the focus is on it, and what the focus does after a text field. */
import { mount, signal, Text, View } from "nsh";
import { Window } from "nsh/desktop";
import { Button } from "./button";
import { Composer } from "./composer";
import { List } from "./list";
import { TextField } from "./text-field";

const SESSIONS = [
  { id: "first", title: "First" },
  { id: "second", title: "Second" },
];

mount(() => (
  <Window id="main">
    <View class="flex-1 gap-3 bg-background p-4">
      <AfterField />
      <Finishing />
      <FinishedWithDraft />
      <ManuallyStopped />
      <Reloading />
    </View>
  </Window>
));

function AfterField() {
  return (
    <View class="gap-2">
      <TextField label="Typed in" value="" onChange={() => {}} />
      {/* A test reads the border to see whether the focus shows, which it cannot for an outline. */}
      <View
        testID="after-field"
        class="h-8 border border-input focus-visible:border-destructive"
        onPress={() => {}}
      />
      <TextField label="Several lines" value="" onChange={() => {}} multiline />
      <View
        testID="after-multiline"
        class="h-8 border border-input focus-visible:border-destructive"
        onPress={() => {}}
      />
    </View>
  );
}

function Finishing() {
  const working = signal(true);
  const draft = signal("");
  return (
    <View testID="composer-finishing">
      <Composer
        label="To the agent"
        value={draft()}
        // The agent is done a while after you start to type.
        onChange={(value) => {
          draft.set(value);
          setTimeout(() => working.set(false), 1000);
        }}
        onSend={() => {}}
        working={working()}
        onStop={() => {}}
      />
    </View>
  );
}

function FinishedWithDraft() {
  const working = signal(false);
  const sent = signal("");
  return (
    <View class="gap-2">
      <Button label="Start" onPress={() => working.set(true)} />
      <View testID="composer-finished">
        <Composer
          label="Unfinished draft"
          value="keep this draft"
          onChange={() => {}}
          onSend={() => sent.set("sent")}
          working={working()}
          onStop={() => {}}
        />
      </View>
      <Text>{sent()}</Text>
    </View>
  );
}

function ManuallyStopped() {
  const working = signal(true);
  const sent = signal("");
  return (
    <View class="gap-2">
      <View testID="composer-manual">
        <Composer
          label="Manually stopped"
          value="send this"
          onChange={() => {}}
          onSend={() => sent.set("manual sent")}
          working={working()}
          onStop={() => working.set(false)}
        />
      </View>
      <Text>{sent()}</Text>
    </View>
  );
}

function Reloading() {
  const sessions = signal(SESSIONS);
  const selected = signal<string | null>("first");
  const reload = () => {
    setTimeout(() => sessions.set([]), 1000);
    setTimeout(() => sessions.set(SESSIONS), 2000);
  };
  return (
    <View class="gap-2">
      <TextField label="Before the list" value="" onChange={() => {}} />
      <Button label="Reload" onPress={reload} />
      <List
        label="Sessions"
        items={sessions()}
        selected={selected()}
        onSelect={(id) => selected.set(id)}
        empty="Nothing here"
        class="h-28"
      />
    </View>
  );
}

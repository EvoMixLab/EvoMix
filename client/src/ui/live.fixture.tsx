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
      <DelayedStop />
      <ManuallyStopped />
      <RepeatedStop />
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
  const sent = signal("");
  let finish: ReturnType<typeof setTimeout> | undefined;
  const finishLater = () => {
    clearTimeout(finish);
    finish = setTimeout(() => working.set(false), 3000);
  };
  return (
    <View testID="composer-finishing">
      <Composer
        label="To the agent"
        value={draft()}
        onChange={(value) => {
          draft.set(value);
          finishLater();
        }}
        onSend={() => sent.set("agent sent")}
        working={working()}
        onStop={finishLater}
        // Keys that go elsewhere have to let Return send, too.
        onPage={() => {}}
      />
      <Text>{sent()}</Text>
    </View>
  );
}

function DelayedStop() {
  const working = signal(true);
  const draft = signal("keep this draft");
  const sent = signal("");
  return (
    <View class="gap-2">
      <View testID="composer-delayed">
        <Composer
          label="Delayed stop"
          value={draft()}
          onChange={(value) => draft.set(value)}
          onSend={() => sent.set("delayed sent")}
          working={working()}
          onStop={() => setTimeout(() => working.set(false), 300)}
        />
      </View>
      <Text>{sent()}</Text>
    </View>
  );
}

function ManuallyStopped() {
  const working = signal(true);
  const draft = signal("send this");
  const sent = signal("");
  return (
    <View class="gap-2">
      <View testID="composer-manual">
        <Composer
          label="Manually stopped"
          value={draft()}
          onChange={(value) => draft.set(value)}
          onSend={() => sent.set("manual sent")}
          working={working()}
          onStop={() => working.set(false)}
        />
      </View>
      <Text>{sent()}</Text>
    </View>
  );
}

function RepeatedStop() {
  const working = signal(false);
  const draft = signal("");
  const sent = signal("");
  let stops = 0;
  let finish: ReturnType<typeof setTimeout> | undefined;
  const finishLater = () => {
    clearTimeout(finish);
    finish = setTimeout(() => working.set(false), 3000);
  };
  return (
    <View class="gap-2">
      <Button
        label="Start repeated"
        onPress={() => {
          stops = 0;
          working.set(true);
          finishLater();
        }}
      />
      <View testID="composer-repeated">
        <Composer
          label="Stop twice"
          value={draft()}
          onChange={(value) => draft.set(value)}
          onSend={() => sent.set("repeated sent")}
          working={working()}
          onStop={() => {
            stops += 1;
            clearTimeout(finish);
            if (stops === 2) finishLater();
          }}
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

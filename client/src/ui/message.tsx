import { Text, View } from "nsh";
import { TextView } from "nsh/base";

const MARKDOWN = {
  codeBlock: "rounded-md border border-border bg-background",
  code: "rounded-sm bg-muted",
};

export interface MessageProps {
  from: "you" | "agent";
  /** Who wrote it, so that the side and the color are never the only sign. */
  name: string;
  /** Plain text for your own message, Markdown for the agent's. */
  text: string;
}

export function Message(props: MessageProps) {
  const own = () => props.from === "you";
  return (
    <View class={`max-w-5/6 gap-1 ${own() ? "items-end self-end" : "items-start self-start"}`}>
      <Text class="text-xs text-muted-foreground">{props.name}</Text>
      <View class={`rounded-lg px-3 py-2 ${own() ? "bg-primary" : "bg-secondary"}`}>
        <If
          when={own()}
          else={
            <TextView
              class="text-sm text-foreground"
              classes={MARKDOWN}
              markdown={props.text}
              selectable
            />
          }
        >
          <Text class="select-text text-sm text-primary-foreground">{props.text}</Text>
        </If>
      </View>
    </View>
  );
}

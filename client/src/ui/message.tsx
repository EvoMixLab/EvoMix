import { Text, View } from "nsh";
import type { JSX } from "nsh";
import { Markdown } from "./markdown";

export interface MessageProps {
  from: "you" | "agent";
  /** Who wrote it, so that the side and the color are never the only sign. */
  name: string;
  /** Plain text for your own message, Markdown for the agent's. */
  text: string;
  /** The text is still arriving, so what it leaves open is shown as it will look closed. */
  streaming?: boolean;
  /** What was sent with the message, shown above its text. */
  attachments?: JSX.Element;
}

export function Message(props: MessageProps) {
  const own = () => props.from === "you";
  return (
    // A width, not a maximum: under a maximum, text that wraps is measured as one line.
    <View class={`w-5/6 gap-1 ${own() ? "items-end self-end" : "items-start self-start"}`}>
      <Text class="text-xs text-muted-foreground">{props.name}</Text>
      <If when={props.attachments !== undefined}>{props.attachments}</If>
      <If when={!own() || props.text !== ""}>
        <View class={`max-w-full rounded-lg px-3 py-2 ${own() ? "bg-primary" : "bg-secondary"}`}>
          <If when={own()} else={<Markdown text={props.text} streaming={props.streaming} />}>
            <Text class="select-text text-sm text-primary-foreground">{props.text}</Text>
          </If>
        </View>
      </If>
    </View>
  );
}

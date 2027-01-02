import { openUrl, Text, View } from "nsh";
import type { JSX } from "nsh";
import { AlertDialog, TextView } from "nsh/base";
import { t } from "nsh/i18n";

// A heading keeps the line height of its own size unless it is given one.
const MARKDOWN = {
  paragraph: "text-sm",
  listItem: "text-sm",
  blockquote: "text-sm",
  heading: "text-sm leading-5",
  heading1: "text-xl leading-7",
  heading2: "text-lg leading-6",
  heading3: "text-base leading-5",
  tableCell: "text-sm",
  taskMarker: "mt-[2.5px]",
  alertIcon: "mt-0.5",
  codeBlock: "rounded-md border border-border bg-background",
  codeBlockCode: "text-sm leading-5",
  code: "rounded-sm bg-muted",
};
// Images would reveal that a message was read, `$` would start a formula and `<div>` would vanish.
const OPTIONS = { images: false, html: false, math: false };
// Any program on the computer can claim a scheme, so an agent's text opens web pages and mail only.
const OPENABLE = /^(?:https?|mailto):/i;

async function openLink(url: string) {
  const opened =
    OPENABLE.test(url) &&
    (await openUrl(url).then(
      (result) => result.opened,
      () => false,
    ));
  if (opened) return;
  await AlertDialog.show({
    title: t("ui.linkNotOpened"),
    description: url,
    actions: [{ id: "close", label: t("ui.close"), role: "cancel" }],
  });
}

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
          <If
            when={own()}
            else={
              <TextView
                class="text-sm text-foreground"
                classes={MARKDOWN}
                markdown={props.text}
                options={{ ...OPTIONS, streaming: props.streaming ?? false }}
                onLinkPress={({ url }) => void openLink(url)}
                selectable
              />
            }
          >
            <Text class="select-text text-sm text-primary-foreground">{props.text}</Text>
          </If>
        </View>
      </If>
    </View>
  );
}

import { openUrl, Text, View } from "nsh";
import { AlertDialog, TextView } from "nsh/base";
import { t } from "nsh/i18n";

const MARKDOWN = {
  codeBlock: "rounded-md border border-border bg-background",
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
              options={OPTIONS}
              onLinkPress={({ url }) => void openLink(url)}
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

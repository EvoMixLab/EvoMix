import { openUrl } from "nsh";
import { AlertDialog, TextView } from "nsh/base";
import { t } from "nsh/i18n";

// A heading keeps the line height of its own size unless it is given one.
const LOOKS = {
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

export interface MarkdownProps {
  text: string;
  /** The text is still arriving, so what it leaves open is shown as it will look closed. */
  streaming?: boolean;
}

/** What an agent has written for people to read. */
export function Markdown(props: MarkdownProps) {
  return (
    <TextView
      class="text-sm text-foreground"
      classes={LOOKS}
      markdown={props.text}
      options={{ ...OPTIONS, streaming: props.streaming ?? false }}
      onLinkPress={({ url }) => void openLink(url)}
      selectable
    />
  );
}

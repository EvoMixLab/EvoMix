import { openUrl, Text, View } from "nsh";
import { TextView } from "nsh/base";
import type { TextViewCodeBlock } from "nsh/base";
import { t } from "nsh/i18n";
import { tellFailure } from "../failure";
import { MarkedText } from "./exact-text";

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
const WRAPPING = {
  ...LOOKS,
  // The box behind it has the color that code has elsewhere.
  code: "rounded-sm bg-background",
  // nsh gives each column a least width, and scrolls sideways if there is no room for it.
  tableGrid: "min-w-0 grid-cols-none auto-cols-fr",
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
  if (!opened) await tellFailure(t("ui.linkNotOpened"), url);
}

export interface MarkdownProps {
  text: string;
  /** The text is still arriving, so what it leaves open is shown as it will look closed. */
  streaming?: boolean;
  /**
   * Nothing is out of sight: code and tables are as wide as the text, and each line of the source is
   * a line of its own.
   */
  wraps?: boolean;
}

/** Code below the words that stand behind its fence, such as "sh". */
function WrappedCode(props: TextViewCodeBlock) {
  const words = () => [props.language, props.meta].filter(Boolean).join(" ");
  return (
    <View class={`gap-1 px-4 py-3 ${LOOKS.codeBlock}`}>
      <If when={words()}>
        {(shown) => <Text class="text-xs text-muted-foreground">{shown()}</Text>}
      </If>
      <MarkedText pieces={[{ kind: "text", text: props.code, count: 1 }]} />
    </View>
  );
}

/** What an agent has written for people to read. */
export function Markdown(props: MarkdownProps) {
  return (
    <TextView
      class="text-sm text-foreground"
      classes={props.wraps ? WRAPPING : LOOKS}
      renderCodeBlock={props.wraps ? WrappedCode : undefined}
      markdown={props.text}
      options={{
        ...OPTIONS,
        streaming: props.streaming ?? false,
        // Of a word such as "[!WARNING]", only an icon would show.
        alerts: !props.wraps,
        preserveLineBreaks: props.wraps ?? false,
      }}
      onLinkPress={({ url }) => void openLink(url)}
      selectable
    />
  );
}

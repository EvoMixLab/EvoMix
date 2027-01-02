import { View } from "nsh";
import { t } from "nsh/i18n";
import { ExactAddress } from "../ui/exact-address";
import { ExactBox } from "../ui/exact-box";
import { ExactFields } from "../ui/exact-fields";
import type { ExactPiece } from "../ui/exact-runs";
import { ExactText, MarkedText } from "../ui/exact-text";
import { Markdown } from "../ui/markdown";
import { Section } from "./Section";

const text = (words: string): ExactPiece => ({ kind: "text", text: words, count: 1 });
const mark = (name: string, count = 1): ExactPiece => ({ kind: "character", text: name, count });

export function ExactTexts(props: { onChoose: (name: string) => void }) {
  return (
    <Section title={t("gallery.exactTexts.title")}>
      <View class="w-full max-w-xl gap-3">
        <ExactText
          label={t("gallery.exactTexts.command")}
          pieces={[
            text(t("gallery.exactTexts.docs")),
            mark("U+202E"),
            text(t("gallery.exactTexts.turned")),
            mark("U+202C"),
            text(t("gallery.exactTexts.comment")),
          ]}
          original={t("gallery.exactTexts.original")}
        />
        <ExactText
          label={t("gallery.exactTexts.input")}
          pieces={[
            text(t("gallery.exactTexts.one")),
            { kind: "emptyLines", text: "", count: 58 },
            text(t("gallery.exactTexts.two")),
            { kind: "spaces", text: "", count: 40 },
            text(t("gallery.exactTexts.three")),
            { kind: "tabs", text: "", count: 20 },
            text(t("gallery.exactTexts.four")),
            { kind: "blanks", text: "", count: 30 },
            text(t("gallery.exactTexts.five")),
            mark("U+200B", 3000),
          ]}
          gap={{
            message: t("gallery.exactTexts.gap"),
            end: [text(t("gallery.exactTexts.nine"))],
            onShowAll: () => props.onChoose(t("ui.showAll")),
          }}
        />
        <MarkedText pieces={[text(t("gallery.exactTexts.arabic"))]} />
        <ExactAddress
          label={t("gallery.exactTexts.address")}
          start={[text("https://")]}
          host={[text(t("gallery.exactTexts.host"))]}
          end={[text("/cookies")]}
          technical="xn--pple-43d.com"
          original={`https://${t("gallery.exactTexts.host")}/cookies`}
          hasMarks={false}
        />
        <ExactFields
          label={t("gallery.exactTexts.fields")}
          fields={[
            {
              name: t("gallery.exactTexts.owner"),
              pieces: [text(t("gallery.exactTexts.ada")), mark("U+200B")],
            },
            {
              name: t("gallery.exactTexts.body"),
              pieces: [text(t("gallery.exactTexts.five"))],
              gap: {
                message: t("gallery.exactTexts.gap"),
                end: [text(t("gallery.exactTexts.nine"))],
                onShowAll: () => props.onChoose(t("gallery.exactTexts.body")),
              },
            },
          ]}
        />
        <ExactBox
          label={t("gallery.exactTexts.plan")}
          original={t("gallery.exactTexts.steps")}
          hasMarks={false}
        >
          <Markdown text={t("gallery.exactTexts.steps")} wraps />
        </ExactBox>
      </View>
    </Section>
  );
}

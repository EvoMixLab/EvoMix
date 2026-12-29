import { View } from "nsh";
import { t } from "nsh/i18n";
import { Message } from "../ui/message";
import { ToolCall } from "../ui/tool-call";
import { Section } from "./Section";

export function Messages() {
  return (
    <Section title={t("gallery.messages.title")}>
      <View class="w-full max-w-xl gap-3">
        <Message
          from="you"
          name={t("gallery.messages.you")}
          text={t("gallery.messages.question")}
        />
        <ToolCall
          name={t("gallery.messages.read")}
          summary={t("gallery.messages.readSummary")}
          status="running"
        />
        <ToolCall
          name={t("gallery.messages.test")}
          summary={t("gallery.messages.testSummary")}
          status="done"
          output={t("gallery.messages.output")}
        />
        <ToolCall
          name={t("gallery.messages.build")}
          status="failed"
          output={t("gallery.messages.buildError")}
        />
        <Message
          from="agent"
          name={t("gallery.messages.agent")}
          text={t("gallery.messages.answer")}
        />
      </View>
    </Section>
  );
}
